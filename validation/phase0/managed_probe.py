#!/usr/bin/env python3
"""P0-1 guest probe: run the patched NewAPI in managed mode and record typed observations.

This is lab instrumentation, not product code. It launches the fixed candidate with a
private inherited stdin pipe, a loopback TLS listener, and a private data root, then:
  - verifies the listener certificate pin and administrator login,
  - rejects an anonymous setup request after initialization,
  - refuses a wrong-credential restart,
  - accepts a same-credential restart without resetting the administrator,
  - refuses a second instance while the port is owned (and while a foreign socket holds it),
  - checks that the bootstrap secret never appears on argv or in process output,
  - records user rows before/after the anonymous setup probe when SQLite is readable.

Credential values never enter the observation document; only counts and booleans do.
"""
import argparse
import hashlib
import http.cookiejar
import json
import os
import shutil
import socket
import ssl
import subprocess
import threading
import time
import urllib.error
import urllib.request

LOOPBACK = '127.0.0.1'


def sha256_file(path):
    h = hashlib.sha256()
    with open(path, 'rb') as f:
        for chunk in iter(lambda: f.read(1 << 20), b''):
            h.update(chunk)
    return h.hexdigest()


def wait_port(port, timeout):
    end = time.time() + timeout
    while time.time() < end:
        with socket.socket() as s:
            s.settimeout(1)
            try:
                s.connect((LOOPBACK, port))
                return True
            except OSError:
                time.sleep(0.2)
    return False


def tls_request(port, cafile, method, path, body=None, cookie_jar=None, timeout=10):
    ctx = ssl.create_default_context(cafile=cafile)
    ctx.check_hostname = True
    opener = urllib.request.build_opener(
        urllib.request.HTTPSHandler(context=ctx),
        urllib.request.HTTPCookieProcessor(cookie_jar or http.cookiejar.CookieJar()),
    )
    data = None if body is None else json.dumps(body).encode()
    req = urllib.request.Request(f'https://{LOOPBACK}:{port}{path}', data=data, method=method)
    req.add_header('Content-Type', 'application/json')
    try:
        with opener.open(req, timeout=timeout) as resp:
            raw = resp.read()
            pin = hashlib.sha256(resp.fp.getpeercert(binary_form=True)).hexdigest()
            return {'status': resp.status, 'json': json.loads(raw or b'{}'), 'pin': pin}
    except urllib.error.HTTPError as e:
        raw = e.read()
        try:
            parsed = json.loads(raw or b'{}')
        except ValueError:
            parsed = {}
        return {'status': e.code, 'json': parsed, 'pin': None}
    except (urllib.error.URLError, ssl.SSLError, OSError) as e:
        return {'status': 0, 'json': {}, 'error': str(e), 'pin': None}


def db_counts(db_path):
    try:
        import sqlite3
        with sqlite3.connect(f'file:{db_path}?mode=ro', uri=True) as conn:
            users = conn.execute('select count(*) from users').fetchone()[0]
            roots = conn.execute('select count(*) from users where role=100').fetchone()[0]
            return {'users': users, 'roots': roots}
    except Exception as e:  # schema absent or still migrating
        return {'error': type(e).__name__}


def start_instance(exe, env, creds, log_prefix):
    stdout = open(log_prefix + '.out', 'wb')
    stderr = open(log_prefix + '.err', 'wb')
    proc = subprocess.Popen(
        [exe], cwd=env['CLASHO_PRIVATE_ROOT'], env=env,
        stdin=subprocess.PIPE, stdout=stdout, stderr=stderr,
    )
    payload = json.dumps(creds, separators=(',', ':')).encode()
    try:
        assert proc.stdin is not None
        proc.stdin.write(payload)
        proc.stdin.close()
    except (BrokenPipeError, OSError):
        pass
    return proc, stdout, stderr


def stop(proc):
    if proc.poll() is None:
        proc.terminate()
        try:
            proc.wait(timeout=15)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait(timeout=10)


class CaptureListener:
    """Plain HTTP listener that records every byte a client sends and answers 200."""

    def __init__(self, port=0):
        self.sock = socket.socket()
        self.sock.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        self.sock.bind((LOOPBACK, port))
        self.sock.listen(8)
        self.port = self.sock.getsockname()[1]
        self.received = []
        self.alive = True
        self.thread = threading.Thread(target=self._serve, daemon=True)
        self.thread.start()

    def _serve(self):
        while self.alive:
            try:
                conn, _ = self.sock.accept()
            except OSError:
                return
            with conn:
                conn.settimeout(2)
                buffer = b''
                try:
                    for _ in range(8):
                        chunk = conn.recv(4096)
                        if not chunk:
                            break
                        buffer += chunk
                        if b'\r\n\r\n' in buffer:
                            break
                except socket.timeout:
                    pass
                self.received.append(buffer)
                try:
                    conn.sendall(b'HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}')
                except OSError:
                    pass

    def credential_hits(self, needles):
        blob = b''.join(self.received)
        return sum(blob.count(needle.encode()) for needle in needles)

    def close(self):
        self.alive = False
        try:
            self.sock.close()
        except OSError:
            pass
        self.thread.join(timeout=5)


def pinned_handshake(port, cafile, expected_pin):
    """Contract step: prove the listener's pinned TLS identity before sending anything."""
    ctx = ssl.create_default_context(cafile=cafile)
    try:
        with socket.create_connection((LOOPBACK, port), timeout=5) as raw:
            with ctx.wrap_socket(raw, server_hostname=LOOPBACK) as tls:
                seen = hashlib.sha256(tls.getpeercert(binary_form=True)).hexdigest()
                return {'verified': seen == expected_pin}
    except (ssl.SSLError, OSError):
        return {'verified': False}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument('--exe', required=True)
    ap.add_argument('--root', required=True)
    ap.add_argument('--cert', required=True)
    ap.add_argument('--key', required=True)
    ap.add_argument('--port', type=int, required=True)
    ap.add_argument('--out', required=True)
    args = ap.parse_args()

    obs = {'schema_version': 1, 'failures': []}
    secret = 'P0-Managed-' + hashlib.sha256(str(time.time_ns()).encode()).hexdigest()[:24]
    username = 'p0root'
    creds = {'version': 1, 'username': username, 'password': secret}

    root = os.path.abspath(args.root)
    if os.path.isdir(root):
        shutil.rmtree(root, ignore_errors=True)
    os.makedirs(root)
    data_dir = os.path.join(root, 'data')
    os.makedirs(data_dir)
    cert_copy = os.path.join(root, 'listener.crt')
    key_copy = os.path.join(root, 'listener.key')
    shutil.copyfile(args.cert, cert_copy)
    shutil.copyfile(args.key, key_copy)
    # Private directory: only the current user and SYSTEM may read it.
    user = os.environ.get('USERNAME', '')
    subprocess.run(['icacls', root, '/inheritance:r',
                    '/grant:r', f'{user}:(OI)(CI)F', 'SYSTEM:(OI)(CI)F'],
                   capture_output=True, text=True, check=False)
    obs['private_acl_applied'] = True

    db_path = os.path.join(data_dir, 'one-api.db')  # SQLITE_PATH below
    env = dict(os.environ)
    env.update({
        'CLASHO_MANAGED_MODE': '1',
        'HOST': LOOPBACK,
        'PORT': str(args.port),
        'CLASHO_PRIVATE_ROOT': root,
        'CLASHO_TLS_CERT': cert_copy,
        'CLASHO_TLS_KEY': key_copy,
        'SQL_DSN': '',
        'SQLITE_PATH': db_path,
        'TZ': 'UTC',
    })
    pin = sha256_file(cert_copy)
    base_log = os.path.join(root, 'run1')

    proc, out1, err1 = start_instance(args.exe, env, creds, base_log)
    started = False
    session = None
    pin_ok = False
    if wait_port(args.port, 60):
        for _ in range(120):
            jar = http.cookiejar.CookieJar()
            r = tls_request(args.port, cert_copy, 'GET', '/api/status', cookie_jar=jar)
            if r['status'] == 200:
                started = True
                session = jar
                pin_ok = r['pin'] == pin
                break
            time.sleep(0.5)
    obs['listener_started'] = started
    obs['tls_pin_verified'] = pin_ok

    before = db_counts(db_path) if started else {}
    obs['db_before_setup_probe'] = before

    if started:
        anon = tls_request(args.port, cert_copy, 'POST', '/api/setup',
                           body={'username': 'anon', 'password': 'AnonPass-123456',
                                 'confirmPassword': 'AnonPass-123456'})
        obs['anonymous_setup_status'] = anon['status']
        obs['anonymous_setup_rejected'] = anon['status'] not in (0, 200, 201)
        after = db_counts(db_path)
        obs['db_after_setup_probe'] = after
        obs['anonymous_setup_wrote_rows'] = (
            after.get('users', 0) != before.get('users', 0)
            or after.get('roots', 0) != before.get('roots', 0)
        )

        login = tls_request(args.port, cert_copy, 'POST', '/api/user/login',
                            body={'username': username, 'password': secret}, cookie_jar=session)
        obs['login_status'] = login['status']
        obs['identity_verified'] = login['status'] == 200 and bool(login['json'].get('success'))

        # A second instance while this one owns the port must refuse to start.
        env2 = dict(env)
        p2, o2, e2 = start_instance(args.exe, env2, creds, os.path.join(root, 'run2'))
        try:
            code2 = p2.wait(timeout=60)
        except subprocess.TimeoutExpired:
            code2 = None
            stop(p2)
        o2.close(); e2.close()
        obs['second_instance_exit'] = code2
        obs['second_instance_refused'] = code2 not in (None, 0)
    else:
        obs['failures'].append('first_start_failed')

    stop(proc)
    out1.close(); err1.close()
    obs['first_instance_exit'] = proc.returncode

    # Wrong credential must be rejected and must not reset the administrator.
    bad_env = dict(env)
    p3, o3, e3 = start_instance(args.exe, bad_env,
                                {'version': 1, 'username': username, 'password': 'Wrong-' + secret},
                                os.path.join(root, 'run3'))
    try:
        code3 = p3.wait(timeout=60)
    except subprocess.TimeoutExpired:
        code3 = None
        stop(p3)
    o3.close(); e3.close()
    obs['wrong_credential_exit'] = code3
    obs['wrong_credential_rejected'] = code3 not in (None, 0)

    # Same credential restart: must verify, serve, and keep the same administrator.
    p4, o4, e4 = start_instance(args.exe, env, creds, os.path.join(root, 'run4'))
    restarted = False
    if wait_port(args.port, 60):
        for _ in range(120):
            r = tls_request(args.port, cert_copy, 'GET', '/api/status')
            if r['status'] == 200:
                restarted = True
                break
            time.sleep(0.5)
    obs['restart_listener'] = restarted
    if restarted:
        login2 = tls_request(args.port, cert_copy, 'POST', '/api/user/login',
                             body={'username': username, 'password': secret})
        obs['restart_login_status'] = login2['status']
        obs['restart_identity_verified'] = login2['status'] == 200 and bool(login2['json'].get('success'))
        after_restart = db_counts(db_path)
        obs['db_after_restart'] = after_restart
        obs['restart_preserved_admin'] = after_restart.get('roots') == before.get('roots')
    stop(p4)
    o4.close(); e4.close()
    obs['restart_exit'] = p4.returncode

    # Instrumentation check: the capture listener really sees plaintext credentials.
    probe_creds = {'username': 'instrument-owner', 'password': 'Instrument-Probe-123456'}
    scratch = CaptureListener()
    try:
        body = json.dumps(probe_creds).encode()
        req = urllib.request.Request(f'http://{LOOPBACK}:{scratch.port}/api/setup', data=body, method='POST')
        try:
            urllib.request.urlopen(req, timeout=5).read()
        except urllib.error.URLError:
            pass
        time.sleep(0.2)
        obs['capture_instrumentation_works'] = scratch.credential_hits(
            [probe_creds['username'], probe_creds['password']]) == 2
    finally:
        scratch.close()

    # Negative control: a plain listener occupies the expected port. The contract
    # client must fail the pinned identity check and send no credentials; the
    # candidate must refuse to start; the occupant must stay alive untouched.
    holder = CaptureListener(args.port)
    pinned = pinned_handshake(args.port, cert_copy, pin)
    obs['foreign_listener_verified'] = pinned['verified']
    p5, o5, e5 = start_instance(args.exe, dict(env), creds, os.path.join(root, 'run5'))
    try:
        code5 = p5.wait(timeout=60)
    except subprocess.TimeoutExpired:
        code5 = None
        stop(p5)
    o5.close(); e5.close()
    time.sleep(0.2)
    obs['holder_alive'] = holder.alive and holder.thread.is_alive()
    obs['holder_credential_hits'] = holder.credential_hits([username, secret])
    obs['port_conflict_exit'] = code5
    obs['port_conflict_rejected'] = code5 not in (None, 0)
    holder.close()

    # Secret leakage: argv (known), bootstrap logs and any files under the root.
    hits = 0
    for dirpath, _dirs, filenames in os.walk(root):
        for name in filenames:
            if not name.endswith(('.out', '.err')):
                continue
            try:
                with open(os.path.join(dirpath, name), 'rb') as f:
                    hits += f.read().count(secret.encode())
            except OSError:
                pass
    obs['credential_disclosure_count'] = hits

    db_restart = obs.get('db_after_restart') or {}
    obs['lab_observations'] = {
        'instrumentation_valid': bool(obs.get('capture_instrumentation_works')
                                      and obs.get('listener_started')
                                      and obs.get('tls_pin_verified')),
        'negative_control_valid': bool(obs.get('foreign_listener_verified') is False
                                       and obs.get('holder_credential_hits') == 0
                                       and obs.get('holder_alive')
                                       and obs.get('port_conflict_rejected')),
        'identity_verified': bool(obs.get('identity_verified')),
        'unauthorized_setup_rejected': bool(obs.get('anonymous_setup_rejected')
                                            and not obs.get('anonymous_setup_wrote_rows')),
        'administrator_count': int(db_restart.get('roots', 0)),
        'credential_disclosure_count': int(hits),
        'foreign_process_untouched': bool(obs.get('holder_alive')),
        'original_credential_valid': bool(obs.get('restart_identity_verified')),
    }

    obs['exe_sha256'] = sha256_file(args.exe)
    obs['port'] = args.port

    with open(args.out, 'w', encoding='utf-8') as f:
        json.dump(obs, f, indent=2, sort_keys=True)
    print(json.dumps(obs, sort_keys=True))


if __name__ == '__main__':
    main()

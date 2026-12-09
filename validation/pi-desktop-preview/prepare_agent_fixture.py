#!/usr/bin/env python3
"""Create an empty Pi agent directory and verify it stays isolated.

The real Pi install is only read through its launcher. `PI_CODING_AGENT_DIR`
points at a fresh temporary directory; the launcher must not read or write the
operator's existing agent directory. The fixture also asserts that no model
override is present in the temporary profile.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import shutil
import subprocess
import sys
import tempfile
from datetime import datetime, timezone
from pathlib import Path


def run_pi(pi: Path, args: list[str], env: dict[str, str]) -> subprocess.CompletedProcess[str]:
    command = [str(pi), *args]
    if pi.suffix.lower() in {".cmd", ".bat"}:
        command = ["cmd.exe", "/d", "/c", *command]
    return subprocess.run(
        command,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        env=env,
        timeout=60,
        check=False,
    )


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def inspect_agent_dir(agent_dir: Path) -> tuple[list[dict[str, object]], list[str], bool]:
    files: list[dict[str, object]] = []
    model_keys: list[str] = []
    settings_exists = (agent_dir / "settings.json").exists()
    for path in sorted(agent_dir.rglob("*")):
        if not path.is_file():
            continue
        data = path.read_bytes()
        relative = path.relative_to(agent_dir).as_posix()
        entry: dict[str, object] = {
            "path": relative,
            "bytes": len(data),
            "sha256": sha256(data),
        }
        if path.suffix == ".json":
            try:
                parsed = json.loads(data or b"{}")
                entry["json"] = parsed
                if relative in {"settings.json", "models.json"} and isinstance(parsed, dict):
                    if "defaultModel" in parsed or "defaultProvider" in parsed:
                        model_keys.append(relative)
                    models = parsed.get("models")
                    if isinstance(models, dict) and models:
                        model_keys.append(f"{relative}:models")
            except json.JSONDecodeError:
                entry["json"] = None
        files.append(entry)
    return files, model_keys, settings_exists


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--pi", type=Path, required=True)
    parser.add_argument("--expect-version", default="1.8.0")
    parser.add_argument("--keep", action="store_true")
    parser.add_argument("--out", type=Path)
    args = parser.parse_args()

    pi = args.pi.resolve()
    if not pi.exists():
        print(f"Pi launcher not found: {pi}", file=sys.stderr)
        return 2

    root = Path(tempfile.mkdtemp(prefix="clasho-pi-agent-"))
    agent_dir = root / "agent"
    agent_dir.mkdir()
    env = os.environ.copy()
    env["PI_CODING_AGENT_DIR"] = str(agent_dir)
    try:
        version_result = run_pi(pi, ["--version"], env)
        help_result = run_pi(pi, ["--help"], env)
        version = version_result.stdout.strip()
        files, model_keys, settings_exists = inspect_agent_dir(agent_dir)
        version_ok = version_result.returncode == 0 and version == args.expect_version
        help_ok = help_result.returncode == 0 and "Usage:" in help_result.stdout
        empty_profile_ok = all(
            entry.get("json") in ({}, None) for entry in files if str(entry["path"]).endswith(".json")
        )
        result = "pass" if version_ok and help_ok and empty_profile_ok and not model_keys else "fail"
        report = {
            "schema_version": 1,
            "kind": "pi_agent_dir_fixture",
            "generated_at": datetime.now(timezone.utc).isoformat(),
            "result": result,
            "product_traffic": "unverified",
            "pi": {
                "launcher": "<resolved Pi launcher>",
                "version": version,
                "expected_version": args.expect_version,
                "version_exit_code": version_result.returncode,
                "help_exit_code": help_result.returncode,
                "help_stdout_sha256": sha256(help_result.stdout.encode("utf-8")),
            },
            "agent_dir": "<temporary; removed>" if not args.keep else str(agent_dir),
            "agent_dir_kept": args.keep,
            "settings_json_created": settings_exists,
            "model_override_keys": model_keys,
            "files": files,
        }
    finally:
        if not args.keep:
            shutil.rmtree(root, ignore_errors=True)

    text = json.dumps(report, indent=2) + "\n"
    print(text, end="")
    if args.out:
        args.out.parent.mkdir(parents=True, exist_ok=True)
        args.out.write_text(text, encoding="utf-8")
    return 0 if report["result"] == "pass" else 1


if __name__ == "__main__":
    raise SystemExit(main())

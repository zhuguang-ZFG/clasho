const readerOrigin = "https://clasho-reader.localhost";

export interface FileGrant {
  sessionId: string;
  displayName: string;
  byteLength: number;
}

class ReaderFileError extends Error {
  constructor(readonly code: string) {
    super(code);
  }
}

async function request(command: string, body: object, signal?: AbortSignal) {
  if (location.origin !== readerOrigin) {
    throw new ReaderFileError("access_denied");
  }
  const response = await fetch(`/__reader/ipc/${command}`, {
    method: "POST",
    mode: "same-origin",
    credentials: "omit",
    redirect: "error",
    referrerPolicy: "same-origin",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(body),
    signal,
  });
  if (!response.ok) {
    const error: { code?: string } = await response.json();
    throw new ReaderFileError(error.code ?? "file_unreadable");
  }
  return response;
}

const nativeReaderFiles = {
  async pick(kind: "document" | "image"): Promise<FileGrant | null> {
    return (
      await request("reader_pick", kind === "image" ? { kind } : {})
    ).json();
  },
  async read(
    sessionId: string,
    offset: number,
    length: number,
    signal: AbortSignal,
  ) {
    return new Uint8Array(
      await (
        await request("reader_read", { sessionId, offset, length }, signal)
      ).arrayBuffer(),
    );
  },
  async identity(
    sessionId: string,
    signal: AbortSignal,
  ): Promise<{ index: string; version: number; byteLength: number }> {
    return (await request("reader_identity", { sessionId }, signal)).json();
  },
  async close(
    sessionId: string,
  ): Promise<{ revoked: boolean; released: boolean }> {
    return (await request("reader_close", { sessionId })).json();
  },
};

export function nativeFile({ sessionId, displayName, byteLength }: FileGrant) {
  return {
    name: displayName,
    size: byteLength,
    read: (offset: number, length: number, signal: AbortSignal) =>
      nativeReaderFiles.read(sessionId, offset, length, signal),
    async identity(signal: AbortSignal) {
      const { index, version } = await nativeReaderFiles.identity(
        sessionId,
        signal,
      );
      return `${version}:${index}`;
    },
    async close() {
      for (;;) {
        const { revoked, released } = await nativeReaderFiles.close(sessionId);
        if (!revoked) throw new ReaderFileError("file_unreadable");
        if (released) return;
        // Native close waits for up to one second before returning pending.
      }
    },
  };
}

export async function selectNativeFile(
  kind: "document" | "image" = "document",
) {
  const grant = await nativeReaderFiles.pick(kind);
  return grant && nativeFile(grant);
}

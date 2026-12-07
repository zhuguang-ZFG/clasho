import { nativeFile, selectNativeFile } from '../../../src/lib/api/nativeReaderFiles.ts';

export const nativeReader = import.meta.env.MODE === 'desktop' ? { fromGrant: nativeFile, select: selectNativeFile } : null;
const errors = {
  access_denied: '当前阅读页没有文件访问权限。',
  unsupported_type: '不支持此文件类型。',
  source_not_local: '仅支持可信本机卷上的文件。',
  not_regular_file: '请选择非空的普通文件。',
  reparse_rejected: '不能打开链接或重解析文件。',
  placeholder_rejected: '请先将文件完整下载到本机。',
  range_invalid: '无法读取该段文件。',
  session_closed: '文件已关闭，请重新选择。',
  file_unreadable: '文件不可读或已被替换。请重新打开。',
  limit_exceeded: '超过文件大小或 12 个同时打开的文件会话上限（PDF 256 MiB、Markdown 2 MiB、图片 8 MiB）。',
  markdown_encoding: '无法读取 Markdown 编码，请使用 UTF-8 或带 BOM 的 UTF-16。',
  busy: '文件操作正在进行，请稍后重试。',
};

export function fileError(error) {
  return errors[error?.code] ?? '无法读取或释放该文件。';
}

export function browserFile(file) {
  return {
    name: file.name,
    size: file.size,
    async read(offset, length, signal) {
      signal.throwIfAborted();
      const data = await file.slice(offset, offset + length).arrayBuffer();
      signal.throwIfAborted();
      return new Uint8Array(data);
    },
    async identity(signal) {
      const { browserIdentity } = await import('./positions.js');
      return browserIdentity(file, signal);
    },
    async close() {},
  };
}

export async function readWhole(file, signal) {
  const chunkSize = 1024 * 1024;
  const read = async (offset, length) => {
    const chunk = await file.read(offset, length, signal);
    if (chunk.byteLength !== length) throw Object.assign(new Error('File changed while reading'), { code: 'file_unreadable' });
    return chunk;
  };
  if (file.size <= chunkSize) return read(0, file.size);
  const bytes = new Uint8Array(file.size);
  for (let offset = 0; offset < file.size; offset += chunkSize) {
    bytes.set(await read(offset, Math.min(chunkSize, file.size - offset)), offset);
  }
  return bytes;
}

export function selectBrowserImage() {
  const input = document.createElement('input');
  input.type = 'file';
  input.accept = '.png,.jpg,.jpeg,.gif,.webp';
  input.hidden = true;
  document.body.append(input);
  return new Promise(resolve => {
    function finish() {
      const file = input.files[0];
      input.remove();
      resolve(file ? browserFile(file) : null);
    }
    input.addEventListener('change', finish, { once: true });
    input.addEventListener('cancel', finish, { once: true });
    input.click();
  });
}

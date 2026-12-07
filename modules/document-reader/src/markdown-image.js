import { fileError, readWhole } from './file-source.js';

const formats = new Map([
  ['png', ['image/png', /\.png$/i]], ['jpg', ['image/jpeg', /\.jpe?g$/i]],
  ['gif', ['image/gif', /\.gif$/i]], ['webp', ['image/webp', /\.webp$/i]],
]);
const maxSize = 8 * 1024 * 1024;
const maxPixels = 8_000_000;
let imageBytes = 0;
let imagePixels = 0;

async function loadImage(file, alt, signal) {
  let bytes;
  let pixels = 0;
  let url;
  const image = document.createElement('img');
  function release() {
    signal.removeEventListener('abort', release);
    image.removeAttribute('src');
    if (url) URL.revokeObjectURL(url);
    url = undefined;
    if (bytes) imageBytes -= bytes;
    if (pixels) imagePixels -= pixels;
    bytes = pixels = 0;
  }

  try {
    try {
      signal.throwIfAborted();
      if (!file.size || file.size > maxSize) throw new Error('图片必须非空且不超过 8 MiB。');
      if (imageBytes + file.size > 4 * maxSize) throw new Error('已达图片容量上限，请先移除其他图片。');
      imageBytes += bytes = file.size;
      const data = await readWhole(file, signal);
      signal.throwIfAborted();
      const { imageSize } = await import('image-size');
      signal.throwIfAborted();
      let dimensions;
      try { dimensions = imageSize(data); }
      catch { throw new Error('图片无法识别，请选择有效的 PNG、JPEG、GIF 或 WebP。'); }
      const { width, height, type } = dimensions;
      const format = formats.get(type);
      if (!format?.[1].test(file.name)) throw new Error('图片内容与所选文件扩展名不匹配，或不支持此格式。');
      if (!Number.isSafeInteger(width) || !Number.isSafeInteger(height) || width < 1 || height < 1) {
        throw new Error('图片尺寸无效。');
      }
      const area = width * height;
      if (!Number.isSafeInteger(area) || area <= 0 || width > 8192 || height > 8192 || area > maxPixels) {
        throw new Error('图片尺寸超限（最长边 8192 像素，最多 800 万像素）。');
      }
      if (imagePixels + area > 3 * maxPixels) throw new Error('已达图片容量上限，请先移除其他图片。');
      imagePixels += pixels = area;
      url = URL.createObjectURL(new Blob([data], { type: format[0] }));
    } finally {
      await file.close();
    }
    signal.throwIfAborted();
    signal.addEventListener('abort', release, { once: true });
    image.alt = alt;
    image.src = url;
    try { await image.decode(); }
    catch { throw new Error('无法显示所选图片：文件可能已损坏。'); }
    signal.throwIfAborted();
    return { image, release };
  } catch (error) {
    release();
    throw error;
  }
}

// A destination from a document is only a visible label. The picker, not the
// destination, determines the file that can be read.
export function bindImage(slot, destination, selectImage, signal) {
  const alt = slot.textContent;
  slot.className = 'md-image-slot';
  if (!destination) {
    slot.append('（未加载）');
    return;
  }
  const action = document.createElement('button');
  action.type = 'button';
  action.textContent = '选择本地图片…';
  action.setAttribute('aria-label', `为「${alt}」选择本地图片`);
  action.title = destination;
  const status = document.createElement('span');
  status.className = 'md-image-status';
  status.setAttribute('role', 'status');
  slot.append(' ', action, status);
  let loaded;
  action.addEventListener('click', async () => {
    if (loaded) {
      loaded.image.remove();
      loaded.release();
      loaded = undefined;
      action.textContent = '选择本地图片…';
      action.setAttribute('aria-label', `为「${alt}」选择本地图片`);
      return;
    }
    action.disabled = true;
    status.textContent = '';
    try {
      const file = await selectImage();
      if (!file) return;
      loaded = await loadImage(file, alt, signal);
      slot.prepend(loaded.image);
      action.textContent = '移除图片';
      action.setAttribute('aria-label', `移除「${alt}」的图片`);
    } catch (error) {
      if (!signal.aborted) status.textContent = error.code ? fileError(error) : error.message;
    } finally {
      if (!signal.aborted) action.disabled = false;
    }
  }, { signal });
}

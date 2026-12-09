import {
  AnnotationEditorType, AnnotationMode, getDocument, PDFDataRangeTransport, PDFWorker, VerbosityLevel,
} from 'pdfjs-dist/build/pdf.mjs';
import { EventBus, FindState, PDFFindController, PDFLinkService, PDFViewer, ScrollMode } from 'pdfjs-dist/web/pdf_viewer.mjs';
import workerUrl from 'pdfjs-dist/build/pdf.worker.min.mjs?url&no-inline';
import 'pdfjs-dist/web/pdf_viewer.css';
import { fileError } from './file-source.js';

const resources = new URL(`${import.meta.env.BASE_URL}pdf-resources/`, document.baseURI);
const chunkSize = 64 * 1024;
const maxReadSize = 1024 * 1024;

class SelectedFileRange extends PDFDataRangeTransport {
  constructor(file, initial, signal, onFailure) {
    super(file.size, initial, true);
    this.file = file;
    this.signal = signal;
    this.onFailure = onFailure;
  }

  async requestDataRange(begin, end) {
    const file = this.file;
    if (!file) return;
    try {
      if (!Number.isSafeInteger(begin) || !Number.isSafeInteger(end) || begin < 0 || begin >= end || end > file.size) {
        throw new RangeError();
      }
      const read = async (offset, length) => {
        const data = await file.read(offset, length, this.signal);
        if (data.length !== length) throw new Error('File changed');
        return data;
      };
      let bytes;
      if (end - begin <= maxReadSize) {
        bytes = await read(begin, end - begin);
      } else {
        bytes = new Uint8Array(end - begin);
        for (let pos = begin; this.file && pos < end; pos += maxReadSize) {
          bytes.set(await read(pos, Math.min(maxReadSize, end - pos)), pos - begin);
        }
      }
      if (this.file) this.onDataRange(begin, bytes);
    } catch (error) {
      if (this.file) this.onFailure(error.code ? fileError(error) : '文件不可读或已被替换。请重新打开。');
    }
  }

  abort() { this.file = null; }
}

export async function openPdf(file, signal, onPassword, onFailure) {
  const initial = await file.read(0, Math.min(file.size, chunkSize), signal);
  signal.throwIfAborted();
  const range = new SelectedFileRange(file, initial, signal, onFailure);
  const port = new Worker(workerUrl, { type: 'module' });
  const worker = PDFWorker.create({ port, verbosity: VerbosityLevel.ERRORS });
  const task = getDocument({
    worker, range, rangeChunkSize: chunkSize, disableAutoFetch: true, disableStream: true,
    cMapUrl: new URL('cmaps/', resources).href, cMapPacked: true,
    standardFontDataUrl: new URL('standard_fonts/', resources).href,
    iccUrl: new URL('iccs/', resources).href, wasmUrl: new URL('wasm/', resources).href,
    enableXfa: false, maxImageSize: 32_000_000, canvasMaxAreaInBytes: 64_000_000,
    verbosity: VerbosityLevel.ERRORS,
  });
  let rejectWorker;
  const workerFailure = new Promise((_, reject) => { rejectWorker = reject; });
  const stop = (crashed = false) => {
    range.abort();
    task.onPassword = null;
    const release = () => { worker.destroy(); port.terminate(); };
    const destroying = task.destroy();
    if (crashed) {
      release();
      void destroying.catch(() => {});
      return;
    }
    const deadline = setTimeout(release, 1000);
    void destroying.then(release, release).finally(() => clearTimeout(deadline));
  };
  let stopped = false;
  const close = (crashed = false) => {
    if (stopped) return;
    stopped = true;
    rejectWorker(new DOMException('阅读已关闭', 'AbortError'));
    stop(crashed);
  };
  signal.addEventListener('abort', () => close(), { once: true });
  port.addEventListener('error', event => {
    event.preventDefault();
    close(true);
    onFailure('PDF 解析进程中断。请重新打开。');
  }, { once: true, signal });
  task.onPassword = onPassword;
  return Promise.race([task.promise, workerFailure]);
}

export function makePageView(container, signal, callbacks) {
  const eventBus = new EventBus();
  const linkService = new PDFLinkService({ eventBus, ignoreDestinationZoom: true });
  linkService.externalLinkEnabled = false;
  const findController = new PDFFindController({ eventBus, linkService });
  const viewer = new PDFViewer({
    container, eventBus, linkService, findController, abortSignal: signal,
    annotationMode: AnnotationMode.DISABLE, annotationEditorMode: AnnotationEditorType.DISABLE,
    enableAutoLinking: false, enablePermissions: true, supportsPinchToZoom: false,
    maxCanvasPixels: 12_000_000, maxCanvasDim: 8192, enableDetailCanvas: false,
  });
  linkService.setViewer(viewer);
  const on = (event, handler) => eventBus.on(event, handler, { signal });
  on('pagesinit', callbacks.init);
  on('pagechanging', ({ pageNumber }) => callbacks.page(pageNumber));
  on('scalechanging', ({ scale, presetValue }) => callbacks.scale(scale, presetValue));
  on('scrollmodechanged', ({ mode }) => callbacks.mode(mode === ScrollMode.PAGE ? 'page' : 'continuous'));
  on('pagerendered', ({ pageNumber, error }) => callbacks.rendered(pageNumber, error));
  on('updatefindcontrolstate', ({ state, rawQuery, matchesCount }) => callbacks.matches(rawQuery, matchesCount, state === FindState.NOT_FOUND));
  on('updatefindmatchescount', ({ matchesCount }) => callbacks.matches(findController.state?.query, matchesCount, false));
  let resizeFrame;
  let lastWidth = 0;
  let lastHeight = 0;
  const resize = new ResizeObserver(() => {
    cancelAnimationFrame(resizeFrame);
    resizeFrame = requestAnimationFrame(() => {
      if (signal.aborted || !container.clientWidth || !container.clientHeight || !viewer.pdfDocument) return;
      if (container.clientWidth === lastWidth && container.clientHeight === lastHeight) return;
      lastWidth = container.clientWidth;
      lastHeight = container.clientHeight;
      viewer.update();
      if (viewer.currentScaleValue?.startsWith('page-')) viewer.currentScaleValue = viewer.currentScaleValue;
      viewer.update();
    });
  });
  resize.observe(container);
  signal.addEventListener('abort', () => { resize.disconnect(); cancelAnimationFrame(resizeFrame); }, { once: true });
  return {
    attach(pdf) { linkService.setDocument(pdf); viewer.setDocument(pdf); },
    close() { viewer.setDocument(null); linkService.setDocument(null); },
    suspend() { viewer.cleanup(); },
    resume() { viewer.update(); },
    page(number) { viewer.currentPageNumber = number; viewer.update(); },
    zoom(value) { viewer.update(); viewer.currentScaleValue = value; },
    stepZoom(direction) {
      viewer.currentScaleValue = String(Math.max(0.25, Math.min(5,
        Math.round(viewer.currentScale * (direction > 0 ? 1.1 : 1 / 1.1) * 100) / 100)));
    },
    rotate() {
      const page = viewer.currentPageNumber;
      viewer.pagesRotation = (viewer.pagesRotation + 90) % 360;
      viewer.currentPageNumber = page;
      viewer.update();
    },
    mode(value) { viewer.scrollMode = value === 'page' ? ScrollMode.PAGE : ScrollMode.VERTICAL; },
    destination(dest) { return linkService.goToDestination(dest); },
    find(query, previous, again) {
      if (!query) { eventBus.dispatch('findbarclose', { source: viewer }); return; }
      eventBus.dispatch('find', {
        source: viewer, type: again ? 'again' : '', query, highlightAll: true,
        caseSensitive: false, entireWord: false, findPrevious: previous,
      });
    },
  };
}

export function thumbnail(page, canvas) {
  const original = page.getViewport({ scale: 1 });
  const viewport = page.getViewport({ scale: Math.min(84 / original.width, 116 / original.height) });
  canvas.width = Math.max(1, Math.ceil(viewport.width));
  canvas.height = Math.max(1, Math.ceil(viewport.height));
  return page.render({ canvas, viewport, annotationMode: AnnotationMode.DISABLE });
}

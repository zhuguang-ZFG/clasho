export default ({ mode }) => ({
  plugins: mode === 'desktop' ? [{
    name: 'native-reader-entry',
    transformIndexHtml(html) {
      return html.replace(/^\s*<input type="file" id="files"[^>]*>\r?\n/m, '');
    },
  }] : [],
  // Keep the standalone reader independent of the desktop app's PostCSS plugins.
  css: { postcss: { plugins: [] } },
  preview: {
    cors: false,
    headers: {
      'Content-Security-Policy': "connect-src 'self'; frame-ancestors 'none'; object-src 'none'; script-src 'self' 'wasm-unsafe-eval'",
      'X-Content-Type-Options': 'nosniff',
    },
  },
});

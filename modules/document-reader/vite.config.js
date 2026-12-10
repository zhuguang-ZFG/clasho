export default {
  preview: {
    cors: false,
    headers: {
      'Content-Security-Policy': "connect-src 'self'; frame-ancestors 'none'; object-src 'none'; script-src 'self' 'wasm-unsafe-eval'",
      'X-Content-Type-Options': 'nosniff',
    },
  },
};

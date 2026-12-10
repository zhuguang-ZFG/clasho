# Z0：Zotero Reader 许可与适配准入（box，2026-12-10）

- `zotero-reader.lock.json`：固定提交、子模块许可、本地补丁、打包证明和打包 npm 许可汇总。
- `patches/zotero-reader-clasho.patch`：对 `8772b0ac` 的本地补丁，作用是移除 structured-document-text，并新增有界 FileSource 传输。全部是原创代码。
- `build-web-manifest.sha256`：补丁后 web 构建的 238 个文件摘要。
- `bundled-npm-licenses.json`：打进 bundle 的 31 个 npm 包及其许可。
- `probe/probe.mjs`：headless Chrome 运行时探针（需要 `puppeteer-core` 和 `/usr/bin/google-chrome`）。

复现：

```bash
git clone https://github.com/zotero/reader.git zr && cd zr
git checkout 8772b0acd415ae225d5baaf2b87732526ea8a546 && git submodule update --init --recursive
git apply <path>/patches/zotero-reader-clasho.patch
npm ci && PDFJS_CONFIG=web bash pdfjs/build
node --test clasho-patches/file-source-transport.test.mjs
mv structured-document-text /tmp/sdt && mkdir structured-document-text
npx webpack --config-name web --json=stats.json
node clasho-patches/verify-no-sdt.mjs stats.json build/web /tmp/sdt   # exit 0 = 产物不含 SDT
node <path>/probe/probe.mjs "$PWD/build/web" demo/pdf/demo.pdf [--source]
```

报告：权威树 `evidence/desktop-reader/product/Z0/20261210-box/`（受阻）和 `20261210-box-patch/`（补丁后复核）。

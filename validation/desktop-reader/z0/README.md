# Z0 锁与许可核对（box，2026-12-10）

`zotero-reader.lock.json` 记录 Zotero Reader 及三个子模块的固定提交、许可发现与阻断项。状态：`admission_blocked`，原因是 structured-document-text 未找到授权。脱敏报告见权威树 `evidence/desktop-reader/product/Z0/20261210-box/REPORT.md`。

复现：

```bash
git clone https://github.com/zotero/reader.git && cd reader
git checkout 8772b0acd415ae225d5baaf2b87732526ea8a546
git submodule update --init --recursive
ls structured-document-text   # 无 LICENSE/COPYING
grep -rln structured-document-text src
```

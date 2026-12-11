# NewAPI 本机运行验证 — 2026-12-11

## 结果

- 固定候选版本：`v1.0.0-rc.52`，source commit `04dfcbb7128982d78b63a2ecb15f6d20c7305f44`。
- 可执行文件 SHA-256：`9b160c0776c55add7814498bec487aa37bf1d91b81a8896aba571831aa66ecb7`，字节数 `144611328`。
- 本机隔离启动通过：子进程身份、监听端口所有权、回环 TLS 证书 pin、`GET /api/status` 与管理员登录 `POST /api/user/login` 均满足启动就绪探测。登录响应需同时满足 HTTP 200、`success=true` 和非空 `data.access_token`。本次测试端口为 `53786`。
- 错误密码的真实响应是 HTTP 200 失败 envelope；探测器拒绝该响应。随后正确密码仍能登录，证明失败探测没有更改管理员凭据。
- 使用 kill-on-close 作业对象停止了本次启动的候选。测试内端口归属断言及测试后外部检查均确认端口无监听者、没有来自暂存目录的候选进程。原有 NewAPI PID `16712`（`C:\Users\zhugu\.new-api-local\new-api.exe`）仍在运行且未触碰；隔离数据目录和重暂存副本均已清理。

相关本机 Rust 测试：`cargo test --manifest-path src-tauri/Cargo.toml managed_newapi --lib`，51 项通过、1 项显式忽略；另显式运行下方 ignored 本机 smoke，1 项通过。

## 门禁和完整性

候选接受字段始终为 `state=staged_only`、`runtimeEnabled=false`、`packageAccepted=false`。同一 Rust `ManagedBackend::start` 入口先返回 `unavailable / managed_backend_candidate_unaccepted`，不返回实例 UUID，也不创建 `active-instance-id`。之后的直接启动只存在于显式忽略的本机 smoke 测试中，不修改 Tauri 资源配置、原 manifest 或接受状态。

原 `candidate-runtime/newapi/manifest.json` 的补丁长度/哈希为 `26977` / `73aede9c21605fc3b487c3447d7d435f643b6d42c776fde0cbc2bc00c44a4c14`，实际补丁为 `27769` 字节 / `59db143ce739d7aa3757fc68efa0c55f61f8059772ea888df44b844bb28d19fc`。本机完整性校验因此先行失败。为测试运行时，使用 `scripts/stage-managed-newapi.mjs` 将同一可执行文件、源码归档和 `validation/phase0/patches/newapi-managed.patch` 暂存到临时目录；新 manifest 仍保持 `staged_only`。原候选目录未被改写。

## 可复验步骤

先用 staging 脚本将固定 EXE、源码归档和补丁生成到新的临时目录，并将该输出放在名为 `newapi` 的子目录下；然后将其父目录设为 `CLASHO_LOCAL_NEWAPI_RESOURCE_ROOT`，运行：

```powershell
cargo test --manifest-path src-tauri/Cargo.toml --lib managed_newapi::supervisor::tests::local_staged_candidate_probe_keeps_product_gate_closed -- --ignored --exact --nocapture
```

该测试先验证 manifest 与三个制品的哈希/长度，再确认产品入口拒绝未接受资源，之后才用独立临时私有数据根直接运行固定 EXE。该本机 smoke 不是发行接受、许可审核、Tauri 安装包验证或隔离 VM 的 P0 验收。

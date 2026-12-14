# 2026-12-15 Windows 本机 Pi 1.10.0 故障矩阵

真实 Pi CLI 使用隔离配置，通过 AgentGateway 访问本机测试上游。设置 CLASHO_PI_CLI 指向 Pi 启动程序后，执行以下命令，8 项通过，0 项失败。

    cargo test --offline --manifest-path src-tauri/Cargo.toml --lib installed_pi_cli_110 -- --ignored --test-threads=1

- 未配置上游时，网关返回 503，唯一失败记录为 upstream_unavailable、not_sent、attemptCount 0。上游收到 0 次请求。
- 收到 PARTIAL 后通过 RPC 发送 abort，Pi 确认取消且进程存活。上游在 5 秒内释放响应流，收到 1 次请求，网关记录 client_cancelled。
- 首个 SSE 事件前断流、事件后断流和 429 各收到 1 次请求。文本、工具往返和接管恢复测试也通过。

本次覆盖 CLI 和后端。桌面控件交互与缩放仍待验收。

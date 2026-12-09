# Windows development environment

Dot-source the environment script from the desktop worktree root, then run commands:

```powershell
. .\scripts\windows-dev-env.ps1
pnpm.cmd test:unit --minWorkers=1 --maxWorkers=4
cargo test --locked --manifest-path src-tauri/Cargo.toml --lib document_reader::tests
```

The script adds the existing Rust installation and GitHub CLI to the current
process PATH and selects Git Bash before the Windows WSL launcher. Node and gh
are then available to the Bash subprocesses used by workflow tests. It changes
only the current session's environment; the user's global PATH and PowerShell
execution policy are unchanged. Use `npm.cmd` and `pnpm.cmd` to avoid invoking
their PowerShell script shims.

Git is discovered under Program Files or the current user's local Programs
directory. For another installation location, set `CONVIA_GIT_ROOT` to the Git
directory. Rust uses `CARGO_HOME` when set, otherwise `%USERPROFILE%\.cargo`.

Required installations: Node.js 24, Git for Windows, GitHub CLI, the toolchain
in `rust-toolchain.toml`, and Visual Studio C++ Build Tools with a Windows SDK.

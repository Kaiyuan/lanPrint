# 版本号维护

发布新版本时**只需修改下表文件**，不要全仓库搜索版本号。

| 文件 | 需要修改的位置 | 说明 |
| --- | --- | --- |
| `Cargo.toml` | `[workspace.package]` 的 `version` | 唯一版本源。`lanprint-core` 和 `lanprint-desktop` 通过 `version.workspace = true` 继承。 |
| `packaging/linux/info` | `"version"` | Linux 应用信息文件。 |
| `packaging/windows/lanPrint.iss` | 第 2 行注释里的 `-DMyAppVersion=`，以及 `#define MyAppVersion` 默认值 | `AppVersion`、安装包输出文件名都引用该定义。 |
| `scripts/install.ps1` | 注释示例 `$env:LANPRINT_VERSION = "vX.Y.Z"` | 仅文档示例，保持与实际版本一致。 |
| `CHANGELOG.md` | 顶部新增 `## X.Y.Z — YYYY-MM-DD` | 中英文条目各一段。 |

## 自动维护，不要手改

- `Cargo.lock`：修改 `Cargo.toml` 后运行 `cargo check --workspace`（或任意 cargo 命令）会自动把 `lanprint-core` / `lanprint-desktop` 的版本同步到 lock 文件。

## 不要修改

- `docs/`、`locales/`、`README*.md`：不包含软件版本号。
- 桥接服务端版本：位于独立仓库 [Kaiyuan/lanprint-bridge](https://github.com/Kaiyuan/lanprint-bridge) 的 `Cargo.toml`，与桌面端发版无关；修改它会触发 Docker 镜像重建。

## 桥接服务端版本

桥接服务端独立发版：在 lanprint-bridge 仓库修改 `Cargo.toml` 的 `version`，推送 `v*` 标签后由该仓库的 Release 流程构建二进制并推送 Docker 镜像（版本号与 `latest`）；推送 `main` 只运行 CI。

## 发版步骤

1. 修改上表文件，版本号递增（补丁位 +1，例如 `2.0.2 → 2.0.3`）。
2. 运行 `cargo check --workspace` 更新 `Cargo.lock`。
3. 运行 `cargo test --workspace --locked` 和 `cargo fmt --all -- --check`。
4. 本地提交，并按需打包安装程序、打 tag、上传发布包（由维护者手动推送）。

## 版本规则

- 已安装的 `2.0.2` 必须能通过自动更新升级，因此新版本号必须大于 `2.0.2`（比较逻辑见 `crates/desktop/src/app.rs` 的 `version_is_newer`）。
- 已发布的版本号不要复用或回退。

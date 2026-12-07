# Changelog

## 2.0.4 — 2026-12-07

### 中文

**连接方式、驱动首选项与队列命名**
- 设备列表显示当前连接方式：局域网直连标记为 **P2P**，云端连接标记为 **中转**。
- Windows 客户端添加打印机时，如果主机打印机驱动已安装在本机，优先用该驱动创建 TCP 队列，系统“打印首选项”与主机驱动完全一致；驱动不存在时仍使用 IPP Class Driver 和主机纸张/纸盒/双面能力注入。
- 已有主机驱动的队列不再被启动时的自动升级改成 IPP 队列，避免首选项被裁剪。
- 本地队列名继续使用 **设备名-打印机名**：超长名称改为截断而不是回退成 `lanPrint-编号`；macOS/Linux 的 CUPS 队列描述也使用同一名称。

### English

**Connection mode, driver preferences and queue naming**
- The device list now shows the transport: direct LAN connections are marked **P2P**, cloud connections are marked **Relay**.
- On Windows, adding a printer uses the host's printer driver over a TCP queue when that driver is installed locally, so the system printing preferences match the host driver exactly. Without the driver, lanPrint keeps using the IPP class driver with injected media, tray and duplex capabilities.
- Queues that already use a host driver are no longer converted to IPP queues by the startup upgrade, so their preferences are preserved.
- Local queue names keep the **device-printer** pattern: very long names are truncated instead of falling back to `lanPrint-<id>`, and CUPS queue descriptions on macOS/Linux use the same name.

## 2.0.3 — 2026-12-06

### 中文

**云端端到端加密**
- 云端桥接链路改为端到端加密：两台 lanPrint 使用由主机授权码派生的密钥，以 ChaCha20-Poly1305 加密全部请求、响应和分片数据。桥接服务器只能转发不透明数据帧，无法读取打印内容、扫描图像、打印机授权码或会话令牌。
- 主机只接受加密的云端请求，仅 `/api/v1/info` 与 `/api/v1/health` 保持明文以便客户端发现主机。旧版客户端无法降级为明文连接。
- 增加重放保护：主机在限定时间窗口内拒绝重复的请求编号；分片顺序、长度与结束标记都被认证，篡改会导致解密失败。
- 移除 `LANPRINT_ALLOW_DIRECT=1` 明文直连路径；云端连接始终通过桥接服务器并端到端加密。
- 升级说明：主机需要在 **设置 → 常规** 中重新输入一次当前授权码以生成密钥；升级前添加的云端设备需要重新添加。局域网直连行为不变。

**仓库拆分**
- 云端桥接服务端拆分为独立仓库 [Kaiyuan/lanprint-bridge](https://github.com/Kaiyuan/lanprint-bridge)，Dockerfile、Docker Compose/Caddy 示例、服务端一键安装脚本和 Docker 发布流程一并迁移。
- 桌面客户端与 GitHub Pages 文档站保留在 [Kaiyuan/lanPrint](https://github.com/Kaiyuan/lanPrint)；桌面端只需构建 `lanprint-desktop`。
- 云端镜像改为在 lanprint-bridge 仓库推送 `v*` 标签时发布（版本号与 `latest`）；桌面端仓库不发布镜像。
- GitHub Actions 全部升级到 Node.js 24 运行时版本。

### English

**End-to-end encrypted cloud relay**
- Cloud relay traffic is now end-to-end encrypted: both lanPrint instances derive a key from the host access code and seal every request, response and chunk with ChaCha20-Poly1305. The bridge only forwards opaque frames and cannot read print data, scans, printer access codes or session tokens.
- Hosts accept sealed cloud requests only; `/api/v1/info` and `/api/v1/health` stay plaintext so clients can discover the host. Older clients cannot downgrade to plaintext.
- Added replay protection: the host rejects repeated request ids within a bounded window, and chunk order, length and final markers are authenticated, so tampering fails decryption.
- Removed the `LANPRINT_ALLOW_DIRECT=1` plaintext direct-connect path. Cloud connections always use the bridge with end-to-end encryption.
- Upgrading: re-enter the current host access code once under **Settings → General** to create the key; cloud devices added before the upgrade must be added again. LAN connections are unchanged.

**Repository split**
- The cloud bridge server is now the separate [Kaiyuan/lanprint-bridge](https://github.com/Kaiyuan/lanprint-bridge) repository. The Dockerfile, Docker Compose/Caddy examples, one-line server installer and Docker publishing workflow moved there.
- The desktop client and the GitHub Pages site stay in [Kaiyuan/lanPrint](https://github.com/Kaiyuan/lanPrint); the desktop repository now only builds `lanprint-desktop`.
- The bridge image is published from the lanprint-bridge repository when a `v*` tag is pushed (version tag and `latest`); the desktop repository does not publish images.
- GitHub Actions were upgraded to Node.js 24 action runtimes.

## 2.0.2 — 2026-11-20

### 中文

**打印**
- 客户端任务改用 PDF 管线；Windows 主机通过 WinRT 渲染 PDF，并用真实打印机驱动输出，支持双面、小册子、纸张、进纸盒、彩色、份数和分辨率。
- 客户端队列优先使用 IPP Everywhere：macOS/Linux 创建驱动无关队列，Windows 使用 Microsoft IPP 类驱动。lanPrint 会把主机打印机的真实纸张、纸盒和双面模式写入 Windows 生成的队列文件，因此系统打印对话框（包括 Word）会显示与主机一致的选项。Windows 会在创建或更新队列时通过提升后的辅助进程请求一次管理员权限；拒绝权限时会安装基础队列。
- 已有的 TCP 队列会在下次手动启动或打开设置时批量修复为 IPP 队列（Windows 只弹一次权限提示），以刷新系统打印能力。
- 新增每台打印机的“打印设置”对话框，主机按打印机真实能力裁剪任务参数。
- 本地打印队列按“设备名-打印机名”命名。
- 测试打印改为彩色 A4 项目介绍页，单面单份，用于检查彩色和套准。
- 修复打印设置窗口关闭、取消无效的问题。

**主机与连接**
- 主机新增“活动”页面：记录设备连接和打印任务，显示时间、设备名以及局域网/云端来源，保留最近 500 条。
- 连接主机后自动打开该主机的打印机列表。
- 修复 macOS 连接 Windows 主机时授权码被误判的问题（Unicode NFC/NFD 规范化与换行处理）。

**界面与系统**
- 顶部按钮改为纯图标，鼠标停留 3 秒显示功能提示。
- 设置窗口内容左右留白对称。
- macOS 菜单栏只显示图标，不再显示软件名称。
- 新增自动更新：默认开启，发现新版本时在底部版本号旁显示黄色提示，点击即可下载安装。
- 修复关闭“开机自动启动”后仍会自动启动的问题：关闭时会同时移除注册表启动项和旧版安装脚本留下的启动文件夹快捷方式，静默更新也不会再重新开启。
- 文档站点支持亮色主题并跟随系统外观。

### English

**Printing**
- Client jobs now use a PDF pipeline; Windows hosts render PDFs through WinRT and print with the real driver, including duplex, booklet, paper, trays, colour, copies and resolution.
- Client queues prefer IPP Everywhere: macOS/Linux get a driverless queue and Windows uses the Microsoft IPP Class Driver. lanPrint writes the host printer's real paper sizes, trays and duplex modes into the generated Windows queue files, so the system print dialog (including Word) offers the same options as the host. Windows asks for administrator approval once through an elevated helper when the queue is created or refreshed; a basic queue is installed if approval is declined.
- Existing TCP queues are repaired to IPP queues on the next manual launch or when Settings opens (one Windows elevation prompt for all of them), refreshing their system capabilities.
- Added per-printer print settings; the host clamps each job to the printer's actual capabilities.
- Local queues are named after the device and printer.
- Test print now sends a colour A4 project page, one-sided and single copy.
- Fixed the print-settings close and cancel actions.

**Host and connectivity**
- New host Activity page records device connections and print jobs with timestamps, device names and LAN/cloud markers, keeping the latest 500 entries.
- Opening a host now shows its printer list immediately.
- Fixed macOS-to-Windows access-code failures by normalising Unicode (NFC/NFD) and stray line breaks.

**UI and system**
- Toolbar buttons are icon-only, with a tooltip after a three-second hover.
- Symmetric padding in the settings content area.
- The macOS menu bar item shows only the icon, without the app name.
- Automatic updates are enabled by default; a yellow marker next to the version opens a download-and-install prompt.
- Fixed autostart still running after it was turned off: disabling now removes both the Run registry value and the Startup-folder shortcut left by older installers, and silent updates no longer re-enable it.
- The documentation site now has a light theme that follows the system appearance.

## 2.0.1

Previous release.

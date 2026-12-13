# LiteLink 0.2.0 · 迁移记录

本项目原名 Link。LiteLink 沿用原有网络标识与 link1. 加入令牌，新安装使用 LiteLink 目录，兼容旧 LinkMesh 目录。

## 设计

- 根项目为 Rust 2024，直接构建 EasyTier 2.6.4 的 Rust 库，不再下载、缓存、查找、启动独立 easytier-core。Tokio、Axum、rustls 和 portable-pty 提供异步运行、Web 服务、TLS、系统终端。前端沿用原生 JavaScript 与 xterm.js。
- 同一程序可运行 mesh 或 serve。两者单独启动，便于分隔网卡管理权限和终端账户权限。Windows 组网在临时目录加载已核对签名的 Wintun DLL。单文件指交付形式，配置和证书持久保存在本机。
- 客户端协议只包含输入输出、尺寸和就绪消息。终端能力由 Windows ConPTY 或 Unix PTY 提供。设备名来自手动登记，连接成功依据目标 PTY 就绪消息，网络状态来自内嵌引擎的地址和路由，不把登记等同于在线。
- 保留旧版配置和令牌格式，旧 Ed25519 自签证书可能与 Chromium 不兼容。使用 new-cert 显式生成 P-256 证书，避免无提示替换既有信任关系。

## 验收

- Rust 1.95.0，Cargo.lock。cargo fmt --check 和六项 Rust 测试通过。上游 http_req 的生命周期写法和 Windows 条件编译的未用导入有编译警告。
- Windows x64 程序在本机运行。Edge 的临时浏览器配置完成旧版密码登录、错误 Origin 拒绝、错误指纹拒绝、目标密码验证、真实本机及跨节点 PowerShell 回显、移动宽度与桌面宽度切换、退出后旧会话失效。PE 导入表没有 Packet.dll 或独立 EasyTier 核心。未在用户 Windows 上创建虚拟网卡或修改防火墙。
- Linux x64 在 WSL Ubuntu 24.04 实测。两个独立网络命名空间中执行 create 和 join，两个 mesh 进程建立 10.83.0.1 和 10.83.0.2 虚拟网卡，双向 ping、TCP 回传、跨虚拟网络 WSS 转发、真实 shell 回显、stty 窗口尺寸和退出断开通过。另测本机双实例。本地交叉构建的两份 Linux ELF 的 glibc 符号版本最高为 2.28。
- macOS Intel 和 Apple Silicon 由 Linux 上的 Rust 目标、Zig C 编译器及 Darwin 链接器交叉编译。检查了 Mach-O 架构和系统库链接，建议在 macOS 13 或更新系统验证。Linux ARM64 为交叉构建。这三个目标未在对应实机运行。未完成外网 NAT 穿透、真实手机、长期压力测试、Win/mac 虚拟网卡或跨操作系统端到端验收。预览包未经开发者签名和公证。

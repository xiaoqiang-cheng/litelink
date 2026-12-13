# LiteLink 0.2.0 · 开发记录

## Windows 控制台

- 设置密码、确认密码与加入网络时，Windows 使用 WriteConsoleW 输出提示，rpassword 继续负责隐藏输入，其他平台沿用原生终端读写。浏览器终端协议不受影响。
- `python tests/windows_console.py target/release/litelink.exe` 在独立的隐藏控制台里分别验证 CP936 与 CP65001，读取真实屏幕缓冲区，检查提示内容、输入不回显和代码页保持不变。

## Web 设置

- 仅使用 LiteLink 配置和双横线参数。令牌前缀改为 `litelink1.`，网络名由密钥摘要与 `litelink-` 前缀派生，不自动读取或转换旧目录。
- 浏览器可管理入口名称、目标设备和密码。读取结果只包含本机名称、实际监听地址、证书指纹、目标登记、实例标识和修订号。入口不把密码散列或网络密钥交给页面。
- 变更写入磁盘后再更新内存。实例标识和修订号约束写入与终端目标选择，防止旧页面覆盖配置或连接到错位的列表项。改密撤销全部会话和入站终端，编辑或移除目标只取消对应转发。
- 网卡与终端服务仍分权运行，浏览器管理不依赖特定平台的 shell，不显示未经确认的连接或保存状态。

## 设计

- 根项目为 Rust 2024，直接构建 EasyTier 2.6.4 的 Rust 库，不再下载、缓存、查找、启动独立 easytier-core。Tokio、Axum、rustls 和 portable-pty 提供异步运行、Web 服务、TLS、系统终端。前端沿用原生 JavaScript 与 xterm.js。
- 同一程序可运行 mesh 或 serve。两者单独启动，便于分隔网卡管理权限和终端账户权限。Windows 组网在临时目录加载已核对签名的 Wintun DLL。单文件指交付形式，配置和证书持久保存在本机。
- 客户端协议只包含输入输出、尺寸和就绪消息。终端能力由 Windows ConPTY 或 Unix PTY 提供。设备名来自手动登记，连接成功依据目标 PTY 就绪消息，网络状态来自内嵌引擎的地址和路由，不把登记等同于在线。
- 使用 new-cert 显式生成 P-256 证书，避免无提示替换既有信任关系。

## 验收

- Rust 1.95.0，Cargo.lock。cargo fmt --check 和五项 Rust 测试通过。上游 http_req 的生命周期写法和 Windows 条件编译的未用导入有编译警告。
- Windows x64 程序在本机运行。Edge 的临时浏览器配置完成登录、入口改名、目标设备增删改、改密与旧会话撤销、错误 Origin 拒绝、错误指纹拒绝、目标密码验证、真实本机及跨节点 PowerShell 回显、移动宽度与桌面宽度切换、退出后旧会话失效。PE 导入表没有 Packet.dll 或独立 EasyTier 核心。未在用户 Windows 上创建虚拟网卡或修改防火墙。
- Linux x64 在 WSL Ubuntu 24.04 实测。两个独立网络命名空间中执行 create 和 join，两个 mesh 进程建立 10.83.0.1 和 10.83.0.2 虚拟网卡，双向 ping、TCP 回传、跨虚拟网络 WSS 转发、真实 shell 回显、stty 窗口尺寸和退出断开通过。另测本机双实例。本地交叉构建的两份 Linux ELF 的 glibc 符号版本最高为 2.28。
- macOS Intel 和 Apple Silicon 由 Linux 上的 Rust 目标、Zig C 编译器及 Darwin 链接器交叉编译。检查了 Mach-O 架构和系统库链接，建议在 macOS 13 或更新系统验证。Linux ARM64 为交叉构建。这三个目标未在对应实机运行。未完成外网 NAT 穿透、真实手机、长期压力测试、Win/mac 虚拟网卡或跨操作系统端到端验收。预览包未经开发者签名和公证。

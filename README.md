# LiteLink 0.2.0 · Rust 预览版

[![CI](https://github.com/xiaoqiang-cheng/litelink/actions/workflows/ci.yml/badge.svg)](https://github.com/xiaoqiang-cheng/litelink/actions/workflows/ci.yml)

正式设备运行 LiteLink，临时设备只用浏览器。EasyTier 2.6.4 以 Rust 库编入程序，组网时直接调用库接口，无须下载、解压或启动 easytier-core。网页资源也在可执行文件内。Windows 组网需要 Wintun，LiteLink 会把内嵌的签名驱动库写入临时目录并按绝对路径加载。

## 下载

在 [GitHub Actions](https://github.com/xiaoqiang-cheng/litelink/actions/workflows/ci.yml?query=branch%3Amain) 打开 main 分支的成功构建，从 Artifacts 选择对应平台。下载构建产物需要登录 GitHub，运行 LiteLink 无须注册账号。解压外层文件后，用 SHA256SUMS.txt 核对平台压缩包和源码包，再解压平台压缩包。

| 系统 | 架构 | 构建产物 |
| --- | --- | --- |
| Windows | x64 | `litelink-windows-amd64` |
| Linux | x64 / ARM64 | `litelink-linux-amd64` / `litelink-linux-arm64` |
| macOS | Apple Silicon / Intel | `litelink-darwin-arm64` / `litelink-darwin-amd64` |

## 快速试用

解压后在普通用户的终端中运行。Windows 使用 PowerShell，macOS 和 Linux 使用系统终端。

```powershell
.\litelink.exe
```

```sh
chmod +x ./litelink
./litelink
```

首次启动设置至少 12 个字符的访问密码，输入时不回显。打开 **https://127.0.0.1:8443**，核对本机打印的证书 SHA-256 与浏览器证书信息。登录，选择设备，点「打开终端」。按 Ctrl+C 停止。程序不注册后台服务，不修改开机启动项。

初始证书为本机生成的自签证书。手机或未配置信任的浏览器可能无法使用。常用域名建议提供匹配域名的可信 HTTPS 证书。以下命令中的 `./litelink` 在 Windows 可换成 `.\litelink.exe`。选项放在子命令前。

## 浏览器设置

登录后，点右上角的「设置」。打开面板不会关闭正在使用的终端。浏览器里的修改在写入入口设备的 `device.json` 后立即生效。

| 页面 | 可用操作 |
| --- | --- |
| 本机 | 修改入口名称，查看实际监听地址，复制本机证书的 SHA-256 指纹 |
| 目标设备 | 添加、编辑或移除设备，最多 64 台。需要输入当前入口密码。编辑或移除会断开到该设备的现有终端 |
| 访问密码 | 验证当前密码，设置新密码。保存后撤销全部登录会话并断开终端，需要重新登录 |

目标设备只保存名称、私网地址和指纹。请从目标设备本机或其他可信渠道取得指纹。入口不保存目标设备密码。若另一个窗口已更改设置，请关闭设置后重新打开并核对。初次设置密码、监听地址、TLS 证书和虚拟网卡仍由命令行管理。

## 手机通过 A 操作 B

```text
手机 ── HTTPS / WSS ── A 的 LiteLink Web 入口 ── 固定证书的 WSS ── B 的 LiteLink Web 入口
                                 │                                   │
                             A 本机终端                          B 本机终端
                                 └──── 已有局域网或 EasyTier 私网 ────┘
```

只访问 A 本身时，不需要 B 或组网。下面示例用 192.168.1.20 代表手机能访问的 A，用 10.83.0.2 代表 A 能访问的 B。替换成实际地址。A 和 B 都用普通用户运行 Web 服务，防火墙只允许需要的来源。

1. 在 B 上运行 `./litelink --listen 10.83.0.2:8443`，设置本机密码并记下证书指纹。
2. 在 A 上运行 `./litelink --listen 192.168.1.20:8443`，首次运行时设置 A 的访问密码。
3. 手机打开 `https://192.168.1.20:8443`，核对证书并登录 A。点「设置 → 目标设备 → 添加设备」，输入名称 `office`、地址 `10.83.0.2:8443`、已核对的 B 指纹和 A 的访问密码，保存。
4. 关闭设置，选择 office，输入 B 的访问密码，打开终端。列表仅显示已登记的设备。网页收到 B 的真实终端就绪消息后才显示「已连接」。

也可以在 A 上先用 `./litelink --listen 192.168.1.20:8443 init` 初始化，再用命令行登记 B 并启动入口。初始化时请指定实际监听地址以生成对应的证书。

```sh
./litelink trust office 10.83.0.2:8443 REPLACE_WITH_B_CERT_SHA256
./litelink --listen 192.168.1.20:8443 serve
```

使用可信证书时改用以下命令，手机打开证书对应的域名。

```sh
./litelink --listen 192.168.1.20:8443 --cert fullchain.pem --key privkey.pem serve
```

入口会处理目标密码和终端内容。只使用自己控制的入口和可信浏览器。终端具有启动账户的全部权限。请选择专用低权限账户。管理员或 root 只允许回环测试，勿向网络转发这样的端口。当前没有多因素认证或分角色授权，建议先在受控网络内使用，勿将终端直接裸露在公网。只操作经授权的设备。

## 建立私人网络

若 A 和 B 已经能通过私网 IP 互通，可以跳过本节。创建虚拟网卡可能需要管理员权限。组网和 Web 服务刻意分成同一个文件的两个命令。请用管理员控制的应用路径和配置目录运行 mesh，另开普通用户终端运行 serve。Web 账户不应能写管理员组网配置。

第一台设备选一个其他成员可达的引导地址。在 Linux 或 macOS 管理员终端运行以下命令。示例的域名需要换成真实地址。

```sh
./litelink --dir /etc/litelink --ip 10.83.0.1 --seed udp://vpn.example.com:11010 create
./litelink --dir /etc/litelink mesh
```

第二台设备运行 join，按提示粘贴第一台生成的令牌。Windows 管理员 PowerShell 示例使用受保护的组网目录。

```powershell
.\litelink.exe --dir "$env:LOCALAPPDATA\LiteLinkNetwork" --ip 10.83.0.2 join
.\litelink.exe --dir "$env:LOCALAPPDATA\LiteLinkNetwork" mesh
```

- 每个成员使用同一个网络令牌。令牌包含网络密钥和引导地址，须保密。引导成员可以同时是普通工作设备。引导不可达时，新成员可用 `--seed` 指向另一已知成员。完全没有可达引导点时不能保证冷启动互联。
- 省略 `--ip` 可使用 EasyTier DHCP。长期登记为终端目标的设备更适合固定地址。选择未被占用的同一私网网段，避免和现有网络重叠。
- 默认监听 TCP 和 UDP 11010。LiteLink 关闭 UPnP，不自动添加 Windows 防火墙放行规则。只允许需要的流量。Linux 需要可用的 TUN，Windows 需要允许 Wintun，macOS 使用 utun。
- `mesh` 显示内嵌引擎的虚拟地址及对端路由数。再用 `ping 10.83.0.2` 和已启用的 SSH 验证。组网不会自动启用 SSH 或授予终端访问权。终端仍需本机启动 Web 服务和手动登记。
- 互联网打洞依赖实际网络，EasyTier 默认可使用外部 STUN 服务。没有强制的 LiteLink 中心管理平台，也无须第三方账号。

## 配置与维护

默认配置目录为 Windows 的 `%APPDATA%\LiteLink`、macOS 的 `~/Library/Application Support/LiteLink` 或 Linux 的 `$XDG_CONFIG_HOME/LiteLink`（通常为 `~/.config/LiteLink`）。可用 `--dir` 指定目录。敏感文件应仅允许所属账户读取。

- 当前版本只使用 LiteLink 自己的配置格式和 `litelink1.` 令牌。请在所有成员上使用同一版本。用全新的配置目录初始化 Web 入口，并创建或加入新网络。程序不会自动迁移或删除历史配置。
- 内置自签证书有效期为 730 天。用 `./litelink --dir ./new-tls --listen 192.168.1.20:8443 new-cert` 在新目录生成 P-256 证书，通过 `--cert` 和 `--key` 指定证书和私钥，重新核对并更新各入口的指纹。
- `./litelink passwd` 修改密码，`./litelink forget office` 移除登记。命令行更改请在停止 Web 进程后进行，再启动生效。组网令牌泄露时需要轮换网络密钥并重新配置成员。移除入口的登记不会撤销已泄露的目标密码。
- Web 登录有效期一小时，15 分钟没有输入和尺寸变化会关闭终端。退出登录撤销当前会话。每进程最多四条终端连接，认证请求全局每分钟最多十二次。关闭连接不会保留可恢复会话。
- 尚无桌面控制、自动组网登记或无人值守服务安装。macOS 产物未经 Apple Developer ID 签名和公证，Windows 程序也未经代码签名，系统可能阻止运行。可用下方命令本地编译。

## 构建与测试

项目根目录是 Rust 包。Rust 1.95、C/C++ 编译环境、protoc 和标准 protobuf 头文件是构建依赖。macOS 使用 Xcode 命令行工具，Windows 使用 MSVC 或 MinGW，Linux 使用 GCC。首次构建需要下载 Cargo.lock 指定的 crates.io 依赖。上游修改见 third_party/README.md。

```sh
cargo build --release --locked
cargo test --release --locked
cargo fmt --check
```

可执行文件位于 `target/release/litelink` 或 `target/release/litelink.exe`。在平台原生环境构建后，可用 `python3 build.py` 生成当前平台压缩包。Node、Python、编译器和 protoc 都不属于运行依赖。

- Linux/macOS 运行 `python3 tests/linux_web.py target/release/litelink`，验证真实 shell、跨节点 TLS、窗口缩放和注销。
- Linux 在支持非特权用户命名空间、TUN、veth、iproute2 和 ping 的环境中运行 `bash tests/mesh.sh target/release/litelink`，验证从令牌创建、两张虚拟网卡到跨网终端的全流程。
- 浏览器测试使用 Node.js 和 playwright-core 1.56.1。运行 `node tests/browser.cjs 可执行文件路径 Chromium或Edge路径`。测试只使用临时配置和本机随机端口。

推送 main、提交拉取请求或手动运行时，GitHub Actions 会在上述五种环境中原生构建，验证格式、单元测试和打包。Linux 和 macOS 运行终端测试，Linux x64 额外验证双节点组网，Windows x64 用 Edge 验证浏览器终端。构建产物保留 14 天。CI 不创建标签或 Release。

本地验收与限制见 [WORKLOG.md](WORKLOG.md)。

# LiteLink 0.4.0 · Rust 预览版

[![CI](https://github.com/xiaoqiang-cheng/litelink/actions/workflows/ci.yml/badge.svg)](https://github.com/xiaoqiang-cheng/litelink/actions/workflows/ci.yml)

正式设备运行 LiteLink，临时设备只用浏览器。EasyTier 2.6.4 以 Rust 库编入程序，组网时直接调用库接口，无须下载、解压或启动 easytier-core。网页资源也在可执行文件内。Windows 组网需要 Wintun，LiteLink 会把内嵌的签名驱动库写入临时目录并按绝对路径加载。

## 下载

在 [GitHub Actions](https://github.com/xiaoqiang-cheng/litelink/actions/workflows/ci.yml?query=branch%3Amain) 打开 main 分支的成功构建，从 Artifacts 选择对应平台。下载构建产物需要登录 GitHub，运行 LiteLink 无须注册账号。解压外层文件后，用 SHA256SUMS.txt 核对平台压缩包和源码包，再选择安装包或便携版 ZIP。

| 系统 | 架构 | 构建产物 |
| --- | --- | --- |
| Windows | x64 | `litelink-windows-amd64` |
| Linux | x64 / ARM64 | `litelink-linux-amd64` / `litelink-linux-arm64` |
| macOS | Apple Silicon / Intel | `litelink-darwin-arm64` / `litelink-darwin-amd64` |

## 安装与开机自启

- Windows x64 双击 `LiteLink-0.4.0-windows-amd64-setup.exe`。安装器需管理员授权，将程序放入 `%ProgramFiles%\LiteLink`，注册按需启动的 LiteLinkMesh 服务并创建快捷方式。安装后从开始菜单以普通用户打开。授权安装的账户可启动网卡服务，其他账户可能仍需 UAC。升级前关闭 LiteLink。若装过 0.3.1，先卸载旧的个人版并保留用户配置。
- Debian / Ubuntu 根据 `dpkg --print-architecture` 选择对应的 DEB，在下载目录运行下面的命令。安装后从应用菜单打开，或以普通用户运行 `litelink`。使用 `sudo apt remove litelink` 卸载。
- 安装不会自动启用启动项。卸载保留用户配置、证书和密码。使用便携版时，移动程序前请先在网页关闭自启。

```sh
sudo apt install ./litelink_0.4.0_$(dpkg --print-architecture).deb
litelink
```

首次完成密码设置后，打开 **设置 → 服务 → 开机自启**，点开关，输入当前设备的入口密码确认。网页会重新读取系统状态。后台启动不打开浏览器，再次打开应用或访问 **https://127.0.0.1:8443** 即可登录。关闭自启不影响当前服务。手动关闭 LiteLink 后，下次系统启动或登录仍按自启设置运行。

| 运行方式 | 生效时间和条件 |
| --- | --- |
| Windows | 当前用户登录后运行。若任务管理器禁用了 LiteLink，还需在那里恢复 |
| DEB | systemd 开机运行，使用设置自启的普通用户身份，无需登录。更改时需本机系统授权 |
| Linux 便携版 | 在支持 XDG 自动启动的桌面登录时运行 |
| macOS 便携版 | 使用当前用户的 LaunchAgent，登录时运行 |

自启仅支持默认配置目录、默认主入口和内置证书管理（含网页导入）。DEB 服务读取 `~/.config/LiteLink`。若本机没有可用的图形授权代理，请由管理员在该普通用户的终端运行 `sudo systemctl enable litelink@$(id -u).service`，关闭时把 `enable` 改为 `disable`。用 `systemctl is-enabled litelink@$(id -u).service` 核对。每台机器只应为一个用户开启，避免争用 8443 端口。

程序自启与组网恢复分别管理。勾选「下次启动 LiteLink 时自动恢复组网」后，程序启动会读取本机配置并尝试恢复。Windows 安装版由服务管理器按需启动网卡，DEB 的 systemd 服务会拉起本用户的本地组网接口。Web 进程不需要管理员权限。macOS 和便携版仍可能要求本机授权。

### Linux 独立网卡服务

DEB 安装服务模板，默认不为所有用户授权。管理员可以为可信的普通用户单独启用，以下命令在该普通用户的终端里执行。启用后，该账户可以管理本机虚拟网络，请避免共用账户。

```sh
sudo systemctl enable --now litelink-mesh@$(id -u).socket
systemctl is-active litelink-mesh@$(id -u).socket
```

组网进程由 systemd 按需启动，校验本地套接字对端 UID，仅授予 CAP_NET_ADMIN。未组网时只有套接字在等待连接。要撤销授权，请先关闭对应用户的 LiteLink 服务，再运行 `sudo systemctl disable --now litelink-mesh@$(id -u).socket`。只要重新启动该用户的系统级 LiteLink 网页服务，它仍会请求启动相应套接字。

## 用网页完成首次组网

1. Windows 解压后以普通用户双击 `litelink.exe`。macOS 和 Linux 给 `litelink` 添加执行权限后运行。桌面环境会尝试自动打开浏览器，默认入口为 **https://127.0.0.1:8443**。核对本机打印的证书指纹。保持程序运行，关闭浏览器不会停止服务。
2. 首次打开时设置设备名称和至少 12 个字符的入口密码。自动打开的首次设置链接包含一次性设置码，有效期 15 分钟。若浏览器没打开，使用本机控制台中的完整设置链接。不要转发此链接。已有密码时直接登录，点右上角「组网」。
3. 第一台设备选「创建网络」。例如用有公网 IP 的服务器创建，填写指向该服务器的域名 `vpn.example.com`，默认补全为 `udp://vpn.example.com:11010`。同一局域网也可以填写能直接访问的电脑内网 IP。需要让其他成员能连接所选地址与端口。仅拥有域名不会自动建立端口映射。
4. 输入当前设备的入口密码并确认。首次组网可能弹出系统网卡授权，请核对程序路径。复制生成的 `litelink1.` 加入令牌，安全地交给其他成员。令牌包含网络密钥，页面 60 秒后隐藏令牌，之后可验证密码重新查看。
5. 其他设备打开 LiteLink，点「组网 → 加入网络」，粘贴令牌，用各自入口密码确认。固定 IP 可留空。创建者自动选取私网 /24 的第一个地址，加入者连接到成员后由 EasyTier DHCP 分配地址。若与局域网冲突，请停止组网并修改地址，所有成员使用同一个私网段和各自唯一的 IP。
6. 在「组网」检查本机虚拟 IP 与实时路由。「发现的设备」可直接填入目标登记表。首次登记需用可信渠道核对目标「本机」页的 SHA-256 指纹，确认端口后保存。已登记的目标可直接选择并用目标自己的密码打开终端。

勾选自动恢复后，下次运行会尝试恢复组网。点「停止组网」会保留配置并关闭自动恢复。停止后可修改引导地址、监听端口、协议和固定 IP，或「退出网络」删除本机网络配置。退出不会撤销已发出的令牌。程序自启和恢复组网分别管理。

Windows 便携版使用 UAC，macOS 使用系统管理员授权。Linux 需要 TUN，未启用独立网卡服务时尝试 pkexec，未安装 pkexec 时尝试已有的非交互式 sudo 授权。无桌面服务器可以用 `./litelink serve` 启动、经受信任的本地转发访问回环入口，或使用下文独立的 `mesh` 命令。请勿给 Web 账户开放通用免密管理员权限。

## 本机组网端口与公网引导地址

- 本机端口可选 1024–65535，默认同时监听 UDP、TCP 的 11010。网页创建网络时只填域名会补全本机端口和协议。若有端口映射，直接填写完整的对外地址，如 `udp://vpn.example.com:32100`。加入者使用令牌中的引导地址，本机可另选空闲端口。不要复用 Web 端口。
- 命令行使用 `--mesh-port 11020 --transport both` 指定本机端口和协议，可选 `both`、`tcp`、`udp`、`proxy`。传给 serve 时作为网页新建网络的初值。修改引导地址后需重新分享令牌或在其他节点更新地址。
- 跨公网只提供 HTTPS 入口时，可以选择「WSS 反代」。本机仅监听回环 WebSocket，由本机反向代理提供可信 TLS 证书。引导地址固定为 `wss://vpn.example.com/mesh`，客户端核对域名和公信证书。所有使用这种令牌的设备都需要 0.4.0 或以上版本。仅引导节点需要配置反向代理。成员间是否能直连取决于网络环境。

在已有的 Caddy HTTPS 站点内，将以下规则放在网页反代之前，并保留原有的网页反代。示例中组网监听端口为 11020，修改此端口时也要同步修改 Caddy。

```caddyfile
@mesh {
    path /mesh
    method GET
    header Upgrade websocket
    not header Origin *
}
reverse_proxy @mesh 127.0.0.1:11020 {
    header_up -Cookie
    header_up -Authorization
    header_up -Forwarded
}
```

## 浏览器设置

| 页面 | 可用操作 |
| --- | --- |
| 本机 | 修改名称，查看主入口，复制当前 HTTPS 证书指纹。组网对外公告的名称在下次启动网络时更新 |
| 组网 | 创建、加入、查看令牌、启停、查看虚拟 IP 和设备、修改地址、退出网络 |
| 目标设备 | 添加、编辑、移除设备，最多 64 台。编辑或移除会断开到该设备的终端 |
| 访问密码 | 改密后撤销所有登录会话并断开终端 |
| 服务 | 设置开机自启，增减额外监听地址，生成自签证书或导入 PEM 证书与私钥，查看依赖许可，关闭 LiteLink |

普通用户通过网页组网时，LiteLink 会在虚拟 IP 上额外监听与主入口相同的端口。默认端口为 8443。界面显示「未开放」时请检查权限、防火墙和端口占用。管理员或 root 运行的网页入口只能使用回环地址。网页可以同时保留本机入口和一个额外入口。进程启动参数 `--dir` 和主入口 `--listen` 由启动时指定，网页不会替换运行中的主入口或访问任意系统路径。命令行指定的 `--cert` 与 `--key` 优先于网页证书，本次运行不可通过网页替换。

使用自签证书时浏览器可能限制访问。可在「服务」中为实际地址生成证书，或导入匹配域名的受信任证书链和未加密的 PEM 私钥。切换后新连接使用新证书，请重新核对并更新其他成员保存的指纹。仅通过经过核验的本机入口上传私钥。

## 手机通过 A 操作 B

```text
手机 ── HTTPS / WSS ── A 的 LiteLink Web 入口 ── 固定证书的 WSS ── B 的 LiteLink Web 入口
                                 │                                   │
                             A 本机终端                          B 本机终端
                                 └──── 已有局域网或 EasyTier 私网 ────┘
```

只访问 A 本身时，不需要 B 或组网。下面示例用 192.168.1.20 代表手机能访问的 A，用 10.83.0.2 代表 A 能访问的 B。替换成实际地址。A 和 B 都用普通用户运行 Web 服务，防火墙只允许需要的来源。

1. 在 B 的「组网」确认网络内入口已开放，在「本机」复制证书指纹。
2. 在 A 的「设置 → 服务」添加监听地址 `192.168.1.20:8443`，用入口密码确认。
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

## 可选的命令行组网

已使用网页启动组网时不要重复启动 mesh。仅在需要独立运行组网进程时执行以下操作。请用管理员控制的应用路径和配置目录运行 mesh，另开普通用户终端运行 serve。Web 账户不应能写管理员组网配置。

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
- 省略 `--ip` 时，创建者自动选址，加入者使用 EasyTier DHCP。长期登记为终端目标的设备更适合固定地址。选择未被占用的同一私网网段，避免和现有网络重叠。
- 默认监听 TCP 和 UDP 11010，可在创建、加入或修改网络时调整。LiteLink 关闭 UPnP，不自动添加 Windows 防火墙放行规则。只允许需要的流量。Linux 需要可用的 TUN，Windows 需要允许 Wintun，macOS 使用 utun。
- `mesh` 显示内嵌引擎的虚拟地址及对端路由数。再用 `ping 10.83.0.2` 和已启用的 SSH 验证。组网不会自动启用 SSH 或授予终端访问权。终端仍需本机启动 Web 服务和手动登记。
- 互联网打洞依赖实际网络，EasyTier 默认可使用外部 STUN 服务。没有强制的 LiteLink 中心管理平台，也无须第三方账号。

## 配置与维护

默认配置目录为 Windows 的 `%APPDATA%\LiteLink`、macOS 的 `~/Library/Application Support/LiteLink` 或 Linux 的 `$XDG_CONFIG_HOME/LiteLink`（通常为 `~/.config/LiteLink`）。可用 `--dir` 指定目录。敏感文件应仅允许所属账户读取。

- 0.3 使用 `network.json` 保存组网配置，不自动迁移旧版 TOML。网页凭据保存在 `device.json`，额外入口保存在 `web-access.json`。网页更换后的证书与私钥保存在 `identity.pem`。不要分享这些文件。
- 内置自签证书有效期为 730 天。用 `./litelink --dir ./new-tls --listen 192.168.1.20:8443 new-cert` 在新目录生成 P-256 证书，通过 `--cert` 和 `--key` 指定证书和私钥，重新核对并更新各入口的指纹。
- `./litelink passwd` 修改密码，`./litelink forget office` 移除登记。命令行更改请在停止 Web 进程后进行，再启动生效。组网令牌泄露时需要轮换网络密钥并重新配置成员。移除入口的登记不会撤销已泄露的目标密码。
- Web 登录有效期一小时，15 分钟没有输入和尺寸变化会关闭终端。退出登录撤销当前会话。每进程最多四条终端连接，认证请求全局每分钟最多十二次。关闭连接不会保留可恢复会话。
- 尚无桌面控制或自动信任登记。macOS 产物未经 Apple Developer ID 签名和公证，Windows 程序也未经代码签名，系统可能阻止运行。可用下方命令本地编译。

## 构建与测试

项目根目录是 Rust 包。Rust 1.95、C/C++ 编译环境、protoc 和标准 protobuf 头文件是构建依赖。macOS 使用 Xcode 命令行工具，Windows 使用 MSVC 或 MinGW，Linux 使用 GCC。首次构建需要下载 Cargo.lock 指定的 crates.io 依赖。上游修改见 third_party/README.md。

```sh
cargo build --release --locked
cargo test --release --locked
cargo fmt --check
```

可执行文件位于 `target/release/litelink` 或 `target/release/litelink.exe`。在平台原生环境构建后，可用 `python3 build.py` 生成当前平台压缩包。安装包构建使用 Python 3.11+ 和 `python3 build.py --installers`，Windows 需要 NSIS 3，Linux 需要 dpkg-deb 和 readelf。已有五份二进制时，可在同时装有这些工具的 Linux 上运行 `python3 build.py --pack-existing --installers`。Node、Python、编译器和 protoc 都不属于运行依赖。

- Linux/macOS 运行 `python3 tests/linux_web.py target/release/litelink`，验证真实 shell、跨节点 TLS、窗口缩放和注销。
- Linux 在支持非特权用户命名空间、TUN、veth、iproute2 和 ping 的环境中运行 `bash tests/mesh.sh target/release/litelink`，验证网页创建与加入、自动分配地址、重启恢复、退出网络和独立 CLI 组网到跨网终端的全流程。此项需要 Python 3.12 或更高版本。
- 浏览器测试使用 Node.js 和 playwright-core 1.56.1。运行 `node tests/browser.cjs 可执行文件路径 Chromium或Edge路径`。测试只使用临时配置和本机随机端口。

推送 main、提交拉取请求或手动运行时，GitHub Actions 会在上述五种环境中原生构建，验证格式、单元测试和打包。Linux 和 macOS 运行终端测试，Linux x64 额外验证双节点组网，Windows x64 用 Edge 验证浏览器终端。构建产物保留 14 天。CI 不创建标签或 Release。

本地验收与限制见 [WORKLOG.md](WORKLOG.md)。

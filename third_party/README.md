# LiteLink 用到的 EasyTier 源码

主程序通过 Cargo 路径依赖编译 EasyTier。源码固定为 [v2.6.4](https://github.com/EasyTier/EasyTier/tree/v2.6.4)，官方 codeload 标签 tar.gz 的 SHA-256 为 352c0866da709415a837405a6ce4f51b8dfae27e5d5c1da1fb4d8f7338e46795。原始工作区锁文件保留在 EasyTier/Cargo.lock，实际构建使用项目根目录的 Cargo.lock。

## 本地修改

- 上游工作区只保留 easytier 和 easytier-rpc-build 两个成员。仓库内包含构建所需的源码、许可和 x64 Wintun，未引入其他上游应用及无关驱动。

- easytier/Cargo.toml 将原上游 Git 依赖换成固定版本的本地路径。启用 tun、wireguard 和 websocket 特性，提供 TUN、TCP/UDP 及 WSS 传输和 ring 加密。LiteLink 修改了 src/tunnel/websocket.rs 的 WSS 客户端，使用 WebPKI 可信根验证主机名和证书，收发端配置 128 KiB 的接收上限。未启用 GUI、Web 管理后台、KCP、QUIC、FakeTCP 或 SOCKS5。
- easytier/build.rs 和 Cargo.toml 去掉旧 Windows 兼容性 thunk，移除不需要的 WinDivert 广播中继模块。Windows 仅通过 network-interface 枚举接口，取消 pnet 的抓包接口回退，避免依赖 Packet.dll。改动涉及 src/common/network.rs、src/instance/mod.rs 和 src/instance/virtual_nic.rs。
- Windows 虚拟网卡创建阶段采用 LiteLink 提供的 Wintun 绝对路径，保留上游 DLL 签名检查。去掉自动添加及删除防火墙规则、清理旧注册表记录及更改网络类别的步骤。保留新网卡的必要配置。Wintun x64 DLL 与 wintun 0.5.0 分发的 amd64 版本逐字节相同，SHA-256 为 e5da8447dc2c320edc0fc52fa01885c103de8c118481f683643cacc3220dafce，Windows 签名核验为 WireGuard LLC。
- 使用 EasyTier 作为库，LiteLink 的网络适配代码位于 src/mesh.rs。修改本地源码后可以从项目根目录重新构建和链接。仅以 LiteLink 所需的特性集测试，未验收上游 GUI 和其他无关目标。

## Git 依赖来源

| 本地目录 | 仓库 | 固定提交 |
|---|---|---|
| deps/http_req | EasyTier/http_req | b10aa9fc0db3067cc3d2174683a87250b80a1ea9 |
| deps/rust-tun | EasyTier/rust-tun | 12378839e7985283df0e4fb536b7137230356db5 |
| deps/service-manager-rs | EasyTier/service-manager-rs | 5eb28f7a686858eea4f4933534ed989d3b71dc2a |
| deps/kcp-sys | EasyTier/kcp-sys | 94964794caaed5d388463137da59b97499619e5f |
| deps/smoltcp | smoltcp-rs/smoltcp | 0a926767a68bc88d5512afefa7529c5ecdade4ea |

EasyTier 的 LGPL v3 许可见 EasyTier/LICENSE。GPL 正文见 GPL-3.txt，Windows 驱动库许可见 WINTUN-LICENSE.txt。其他依赖的声明和链接见项目根目录 THIRD_PARTY.txt。

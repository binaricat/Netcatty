# 本机 RDP 实验台

## Standard High、TLS 和 NLA 的登录与重连

在有本地 Docker 和 `nsenter` 网络命名空间权限的 Linux 环境运行
`cargo test --locked -p netcatty-transport --test rdp_desktop_echo --no-run`。
用输出中的可执行文件路径分别运行 `bash scripts/test-lab/rdp/echo-lab.sh rdp <路径>`、
`bash scripts/test-lab/rdp/echo-lab.sh tls <路径>` 和 `bash scripts/test-lab/rdp/echo-lab.sh nla <路径>`。
脚本构建镜像后，在禁网容器的回环接口上使用一次性账户。只有看到点击输入 `a` 的画面、重连后保留 `a`、再点击输入 `b` 得到 `ab` 的对应颜色才算通过。Standard 还要确认两次均为 High 和 RC4-128，TLS 与 NLA 均要核对证书指纹。

### 11d3.3 Linux 目录映射（默认关闭）

默认台保持 `rdpdr=false`。Linux 用 `cargo test --offline --locked -p netcatty-transport --lib -- rdpdr` 复验 IronRDP 0.9.0 协商、设备公告和移除、请求解码、应答、根目录普通文件枚举、偏移读写、只读拒写、关闭与撤销后旧句柄失效以及跨会话隔离。

独立 TLS 靶在 Shared folders 点 Reconnect for folder sharing，再点 Add Folder 两次，仅选择两个合成目录。第一个保留只读（NCRO），第二个关闭 Read-only（NCRW，可修改、重命名及删除）。用移除按钮撤销，先停止本地访问，普通重连不恢复。授权计数不证明客体挂载，另在客体核对两份 seed.txt、仅 NCRW 可新建 reply.txt 和撤销后的旧句柄与新打开。

独立 `netcatty-rdp:1` 容器禁网、无宿主目录、只传 `/dev/fuse` 时能打开设备，但缺 `fusermount`，空临时目录的 FUSE 挂载返回 permission denied。不要增加特权或修改默认靶。下文使用允许 FUSE 的独立虚拟机，用合成目录从远端核对双向字节、只读拒绝修改和删除、撤销后旧句柄及新请求失效。

Linux、本地 Docker Engine 28+、Bash、Python 3。仅在可信开发机使用，勿用远程 Docker context。仓库根目录执行：

```sh
r=scripts/test-lab/rdp
$r/lab start
$r/lab ready
docker exec netcatty-rdp-$UID openssl x509 -in /etc/xrdp/cert.pem -noout -fingerprint -sha256
```

服务就绪只检查回环发布、sesman、RDP 协商和 TLS 握手。首次构建需联网；Debian 12 基础镜像按摘要固定，直接依赖见 Dockerfile。若上游移除指定包版本，构建会失败，保留本地镜像缓存。容器限 1 CPU、512 MiB、128 个进程。宿主只发布 127.0.0.1:23389；专用桥接网络关闭容器互通，stop 同时删除网络。

Electron 和 GPUI 均选 RDP、127.0.0.1、23389、用户 lab、TLS（非 NLA）。在独立测试 profile 使用 `docker exec netcatty-rdp-$UID cat /run/password | xclip -selection clipboard`，只在私有 X11 无剪贴板历史时使用，粘贴后清空。不要打印、持久保存口令或在此桌面输入真实数据。核对 SHA-256 后选 Accept Once。每次重建更换口令和自签证书，证书有效一天。

## Windows 指针回归

在 1:1 和适应窗口下，分别把鼠标移到桌面和文本框，再移回桌面。点击后核对远端坐标回显。远端指针已经画在帧内时，画面中只能看到一个指针。移到黑边、工具栏或切走标签页，本地指针应恢复。`PrintWindow` 不含系统光标，需同时用 `WindowFromPoint` 核对命中的窗口，再读 `GetCursorInfo` 的 `CURSOR_SHOWING` 和光标句柄。

保持鼠标停在远端文本框，按一次左方向键，等待窗口重绘后再次检查，本地箭头不应出现。不要仅用字母键验证，打字时自动隐藏光标可能掩盖问题。打开缩放菜单并把鼠标移到菜单上，应能看到本地指针。

回到远端图像内，输入一个字母后仅移动一次鼠标，停在同一指针区域，不点击。立即读取 `GetCursorInfo`，不要主动再发 `WM_SETCURSOR`，以免掩盖 GPUI 在首次移动时恢复箭头的问题。

另用能发送系统指针更新的 RDP 服务依次发送 `PTR_DEFAULT`、`PTR_NULL`、`PTR_DEFAULT`，预期本地可见标志依次为 1、0、1。停在隐藏区域时移出画布也应恢复。仅在 X11 设置全透明图案不能替代此项：部分 xorgxrdp 版本会跳过它，不发送隐藏指令。

## GPUI 实窗验收

另需 jq、Xvfb、xauth、dbus-run-session、xdotool 和 ImageMagick。`$r/gpui /绝对路径/fs-bin` 在独立 Xvfb 启动，临时 HOME 和 XDG 位于 /dev/shm，退出时删除。另一个终端 export 启动器显示的 DISPLAY 和 XAUTHORITY，执行以下操作，每步用 `import -window root screen.png` 核对画面后再继续：

```sh
xdotool search --name Netcatty windowfocus windowmove 0 0 windowsize 1400 900
xdotool mousemove 340 203 click --repeat 2 1
# 核对证书后
xdotool mousemove 750 657 click 1
# 等待 NETCATTY / RDP LAB
xdotool mousemove 490 345 click 1 key r d p 7 2
xdotool mousemove 1378 53 click 1
# Session Disconnected 后点 Reconnect，再核对证书并点 Accept Once
xdotool mousemove 852 565 click 1
xdotool mousemove 750 657 click 1
# 等桌面恢复
xdotool mousemove 940 620 click 1 key x 9
```

## 双端复验（2026-12-13 Linux）

Electron 2006ae15 用独立 Xvfb、HOME、XDG 和 `--user-data-dir`，Quick Connect 输入 `rdp://lab@127.0.0.1:23389`。确认用户名、输入临时密码、核对证书，在 xrdp Xorg 登录页再输入一次临时密码并点 OK。断开后回到 Vault，重复 Quick Connect。不要将密码写进 URI。

实测用独立容器、专桥和 24389 避免端口冲突。205e6ae7 禁用全部通道时 GPUI 可用，但 Electron 登录后报 `[SVC] reason: channel not found`。现在仅启用 drdynvc，保留动态分辨率，禁用设备、音频和剪贴板共享。重建后 fs-bin（fs.sha256 两项通过）和 Electron 均回显 490,273 与 rdp72，重连同一 Xorg :10 后 940,548 与 rdp72x9。坐标随视口变化。两端协商 TLS 1.3，未覆盖 NLA。

`docker exec netcatty-rdp-$UID tail -40 /var/log/xrdp-sesman.log`：UTC 首连授权后、重连登记后各见一次 scp_process_msg 和 trans_check_wait_objs 错误（Electron 15:33:41、15:34:08；GPUI 15:35:01、15:35:11）。断开时未新增，未阻断本次桌面或输入；不能据此忽略其他会话失败。

退出客户端后 `$r/lab reset` 销毁并重建空桌面，`$r/lab stop` 删除容器及会话，随后 ready 应失败。可选 `docker image rm netcatty-rdp:1` 删除本地标签。不要清理共享 Docker 缓存。

## 隔离 HTTP CONNECT 对照

使用仓内镜像另启一次性靶机，不改默认 `lab`。保留资源限制，不发布端口、不挂载目录。以下命令需要本机网络命名空间权限：

```sh
c=$(docker run -d --network none --init --memory 512m --cpus 1 --pids-limit 128 --tmpfs /run --log-driver none netcatty-rdp:1)
trap 'docker rm -f "$c"' EXIT
pid=$(docker inspect -f '{{.State.Pid}}' "$c")
echo "network namespace PID: $pid"
nsenter -t "$pid" -n python3 scripts/test-lab/rdp/connect.py
```

另一个终端用同一 `nsenter -t "$pid" -n` 前缀启动私有 Xvfb 和客户端，沿用上面的临时 HOME、XDG、口令及证书核对要求，容器 ID 改用 `$c`。不要直接运行 `gpui`，它连接默认实验台。主机和 `rdpConfig` 的端口均为 3389，主机增加 `"proxyConfig":{"type":"http","host":"127.0.0.1","port":23389}`。代理只接受 `CONNECT 127.0.0.1:3389 HTTP/1.1`。

核对两次 CONNECT、输入 `rdp72` 和重连追加 `x9`。断开后仅停代理，保持第一个终端和靶机运行。确认 3389 仍监听、23389 已关闭，再点 Reconnect 应报 HTTP 代理连接被拒，不能直连。最后关闭客户端并退出第一个终端。此用例不开启 RDPDR。

## 启用 RDPDR 的临时 xrdp 环境

另用支持 TLS、可自动登录并启用 rdpdr 的一次性 xrdp 服务，映射至本机回环端口。不要使用上文禁用设备通道的容器。配置 NETCATTY_RDP_TEST_USER、NETCATTY_RDP_TEST_PASSWORD 和 NETCATTY_RDP_TEST_PORT，仅传入实验账号。运行应用测试二进制并追加以下参数。

```
real_xrdp_remembers_only_selected_folder_across_connections --ignored --test-threads=1
```

该用例对回环实验服务自动确认临时证书。首次连接等待真实画面后共享一个临时目录并选择下次恢复。第二次连接不手动开启通道，核对恢复的路径、只读和开关，移除后检查记录已清除。未设置客体探针时仅核验客户端恢复流程。Linux FUSE 挂载和实际读写见下节，Windows 盘符仍需实机验证。

### 从 xrdp 客体核对真实文件

Linux 客体需有 FUSE 3、匹配内核的 fuse 模块、可用的 /dev/fuse 和 fusermount3，启用 rdpdr 并将 FuseMountName 设为 thinclient_drives。仅在隔离的实验虚拟机内安装 `scripts/test-lab/xrdp_drives.py` 为 /drives.py，和音频实验共用时将 xrdp_sound.py 放在 /tone.py。SSH 回环端口 22222 映射到临时客体，rdpfixture 的实验公钥仅允许以下强制命令。

```
restrict,command="/usr/bin/python3 /drives.py" <一次性公钥>
```

在上一节的环境变量之外，NETCATTY_RDP_DRIVE_FIXTURE 指向临时目录，其中 bootstrap 为本次实验私钥，known_hosts 仅含本次客体的 [127.0.0.1]:22222 主机公钥。运行同一个忽略用例，追加 --show-output 即可检查客体回执。全部路径属于临时环境，测试结束后销毁虚拟机和临时目录。

- 两次 TLS 登录读取 NCRO/source.txt 的固定内容与修改时间，拒绝新建文件与目录、打开读写句柄、覆盖和删除。
- 第二次登录切换权限，客体通过 NCRW/reply.txt 新建文件，重新以读写模式打开并从第 6 字节偏移处写入，创建、读取并删除中文子目录及其中的文件，再修改文件时间，客户端逐字节核验和检查 mtime。
- 客体以 O_DIRECT 打开文件，实际读到 13 字节后通知客户端移除设备。等待卷消失，再检查旧句柄和重新打开的结果。要求回读时绕过页缓存。
- 传输单测另核对三类目录信息、基本信息、隐藏属性、按 4096 字节计算的分配空间，以及预分配和非法文件长度不得截短已有内容。

### 文件覆盖与创建

- `session/tests/dispositions.rs` 用 IronRDP 请求和实际编码的响应逐项核验六种打开方式，覆盖已有与不存在的文件、返回状态、文件 ID、Information 和实际字节。另验只读、跨目录、硬链接、符号链接、重复打开目录。
- 客体脚本在中文目录内对已有文件排他新建，应失败且内容不变。再以读写方式打开，显式截断至零、写入更短的内容、追加并回读。启用 `NETCATTY_TRACE_CREATE=1` 可检查打开方式、EOF 和分配长度，不打印路径或文件内容。
- xrdp 0.10.3 的 FUSE 挂载中，单用 Python `Path.write_bytes` 覆盖旧文件时实测仅收到 FILE_OPEN 和普通写入，没有收到截断请求。将 nested 覆盖为 new 会留下 newted。客户端无法从这种请求区分局部修改与截断，按写入偏移推断截断会破坏局部修改。显式 `truncate(0)` 才能验证这条链路。Windows 服务端仍需实测。

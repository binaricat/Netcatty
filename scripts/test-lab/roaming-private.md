# Linux 普通版漫游恢复（11b3.3）

在专用 Linux 测试机仓根执行，只使用可信的现成普通版和本地工具。脚本不安装依赖、不运行 Cargo。不要把脚本或程序放在 `/tmp`、`/run`、`/var/log` 下，隔离后这些目录会被遮住。

```sh
df -h . /tmp "${CARGO_HOME:-$HOME/.cargo}"
bin=target/linux-private/debug/netcatty-gpui
bash scripts/test-lab/roaming-private.sh et "$bin"
bash scripts/test-lab/roaming-private.sh mosh "$bin"
```

需要 root、可创建网络/PID/挂载命名空间并挂载 tmpfs 的 util-linux、GNU timeout、iproute2、OpenSSH 客户端和服务端、Xvfb、xauth、xdotool、xlsatoms、D-Bus、busctl、系统 Python 3.10+ 和 GI Atspi 2。按协议准备 ET 6.2.11 的 `et`、`etserver`、`etterminal`，或 Mosh 的 `mosh-client`、`mosh-server`。使用系统 PATH 和 `/usr/local/bin`，以输出的实际客户端路径为准。程序优先选择随包资源，不能由 PATH 版本推断随包版本。正式 `b2d9e4a8` 的 ET 使用 `-p`，不覆盖 `e8655680` 所在候选的 `--port`、7.1 日志和引导目录清理。

入口预留根卷 68 GiB 加 64 MiB、可用内存 7 GiB。验证命名空间已切换且只有回环后才启用私有 `lo`。临时 passwd 仅在私有挂载中生效。专用 OpenSSH 监听回环 24491，ET 服务监听 24492，复用 `et_loopback.relay` 计数；不使用 Docker、宿主账号或现有服务。仅合成配置关闭主机密钥确认。每次启动都用临时密钥、独立 HOME/XDG、会话总线和 Xvfb。只从 shell 入口启动，勿直接调用 Python。

首轮直接向恢复的活动终端输入命令，不点击补焦。仅断开私有回环，ET 还关闭中继连接。6 秒后输入 A、B，再等 1 秒确认尚无回执。恢复后核对同一客户端、同一远端 Shell PID、合成 UID 和完整顺序 `first → queuedA → queuedB → resumed`。ET 中继累计连接数必须增加。正常关窗退出 0，保留活动标签；用应用自己写出的档案冷开，`cold` 首命令须到新 Shell，再次正常关闭。两行 `normal close` 加脚本退出 0 表示该协议通过。一次复跑不新增覆盖计数。

任一步失败即停止；超时 110 秒后终止，5 秒后强制结束。命名空间初始进程退出时内核回收其余进程和私有挂载，临时用户、密钥、回执、运行日志和配置随 tmpfs 消失。无需操作宿主网络、服务或清理共享目录。

## 11b2.1 Vault 首键和迟连

指定普通版 `BIN`。下列场景不写恢复档或关闭验证，只在私有 HOME 固定本轮生成的主机公钥。前四种模式各跑两种协议，全部应收到相同远端 PID 的命令和退出回执并回收客户端。`late` 另计：挂起私有 sshd，确认连接待处理，在快速切换框输入 before；恢复后不点击，输入 after，原框须读到 beforeafter。

```sh
for mode in direct-combo click-combo direct-split click-split late; do
    for protocol in vault-mosh vault-et; do
        FOCUS_CASE=$mode bash scripts/test-lab/roaming-private.sh "$protocol" "$BIN" || exit 1
    done
done
```

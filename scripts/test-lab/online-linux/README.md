# Linux 联网恢复回归（10b-161）

在仓根运行，参数为已有的普通 Linux 构建目录。先确认工作卷、Cargo 缓存和临时卷余量。不要外套编译锁。

```sh
df -h . "${CARGO_HOME:-$HOME/.cargo}" /dev/shm
grep MemAvailable /proc/meminfo
python3 -B scripts/test-lab/online-linux/run.py target/linux-private
```

需要 Python 3.11+、dbus-python、PyGObject、dbus-run-session、util-linux、允许 `unshare -n` 的测试机、可执行的 `/dev/shm` 和 PATH 中的 rustup（已安装 1.100.1）。仅支持 `debug/build/包名/哈希/{fingerprint,out}` 布局，普通版应用指纹必须唯一。使用可信本地缓存，保留原 Cargo Home、ashpd 0.13.13 源码和 zbus 5.19.0。缺少依赖时停止，不要为本检查重建应用。

入口清空继承的总线配置，检查独立网络命名空间和仅有回环设备，再非阻塞获取 `/tmp/netcatty-cargo.lock`。按应用指纹复用依赖，仅补 ashpd 的 `network_monitor` 和探针，链接完成即交锁。随后在新会话总线上运行模拟 Portal v3。不要直接启动内部脚本。测试不改宿主网络，不连接真实同步服务。

根卷须余 68 GiB 以上，内存按 7 GiB 提前停止以保留 6 GiB。私有 tmpfs 预算 512 MiB，单文件上限 150 MiB，采样到 350 MiB 即停。90 秒超时、失败和正常退出均由入口清理临时目录；不删除共享缓存或锁文件。

只验降级时，在命令末尾加 `--degraded`。私有总线不加载系统服务目录，先确认 Portal 没有所有者且不能自动激活。启动后依次提供 v1、v2：v1 只读版本，不调用 GetAvailable；v2 在线首采不触发。`None` 表示模拟查询错误，应中断离线到在线的连续性并清除未消费的恢复事件。随后有效恢复只消费一次，再次查询失败后 Drop，服务恢复不再引发查询。成功输出 `PASS: missing → v1 → v2`，不重跑下面的默认场景。

成功输出 `PASS: 13 reads`。这是同一条回归的取样次数。Rust 直接包含生产 `listen`、`observe`、`take_online`、`Drop` 和原 Tokio bridge。最小 Tokio 入口自行创建观察任务，未运行 GPUI `start`、主窗调度或同步。Python 仅模拟服务和断言：首采、重复不触发，恢复与突发各消费一次；离线换服务后在线首采不触发，随后恢复仍可消费；Drop 后引用数降至 1，再发两次信号不新增查询。此结果不覆盖真实桌面 Portal。

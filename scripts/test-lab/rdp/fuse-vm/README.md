# 独立 RDPDR 实验台（部分验证）

仅在可信 Linux x86_64 本机 Docker 28+ 使用，需 Bash、Python 3。默认实验台不变。QEMU 7.2 TCG 在非特权容器中运行 Debian 6.1.194-1、FUSE 2.9.9、xrdp 0.9.21.1。容器限 1 CPU、1408 MiB，无宿主设备或目录映射。仅发布 127.0.0.1:25389，访客禁外连。依赖版本可能下架，请保留镜像。

```sh
v=scripts/test-lab/rdp/fuse-vm/vm
$v build
$v start
$v ready
$v cert
$v status
```

比较 TLS 与访客证书 SHA256。用户 lab，仅把 `$v password` 管道送到隔离客户端的口令输入，禁用跟踪、日志和保存。串行执行命令。`$v reset` 销毁重建并更换身份，`$v stop` 移除容器和网络。

独立对照：新启动后另一个终端执行 `bash scripts/test-lab/rdp/fuse-vm/control`。它在容器临时目录创建两份样本，使用私有 Xvfb 和 FreeRDP 2.11.7，NCRO 目录禁止创建文件。实测 TLS、Xorg、FUSE mounted 通过，但通道 READY 后两盘仍 ENOENT。不能据此判定产品结果。对照结束执行 reset 再接应用。

应用端 `d=$($v seeds)`，只授权 `$d/NCRW` 可写、`$d/NCRO` 只读。分别对两盘执行下列命令，替换盘名。仅在 hold 返回 held-direct 后才能判读撤销。撤销前对照应读到 8 字节且新打开成功；撤销后两者应失败，需结合客户端请求确认原因。

```sh
$v baseline
$v drives
$v hold NCRW
$v trace-write NCRW
# 检查 NCRW/reply.txt 精确为 guest-ok 加换行，NCRO 不得生成文件。然后在应用撤销。
$v after NCRW
$v stop
```

`status` 保留原有输出。`drives` 只列 NCRW、NCRO，去掉客户端后缀。`trace-write` 代替 `write` 执行一次排他创建，显示访客请求意图和结果，不代表实际 RDPDR CREATE 参数；路径查找也可能先失败。线上的访问掩码、创建方式和选项需由客户端解码时单独记录。

`baseline` 用访客 lab 身份在独立临时目录排他创建、写入并回读，自动清理。`seeds` 返回前在客户端 NCRW 目录创建、比对并删除同名样本，不对 NCRO 做写入探测。两项都绕开 RDP，不能替代客户端回执。断开并检查后手动删除本轮 seeds 返回的临时目录。stop 不删除客户端数据。

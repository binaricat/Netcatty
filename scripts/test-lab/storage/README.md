# 本地存储实验台

Linux x86_64，Python 3.10+（含 venv）、curl 8。Ubuntu 缺依赖时安装 `sudo apt install python3-venv curl`。首次联网从 PyPI 安装 WsgiDAV 4.3.3、Cheroot 11.1.2，从官网下载并校验 rclone 1.73.2。无需 Docker、云账号或管理员权限。

```bash
lab=scripts/test-lab/storage/lab.py
run=$(python3 "$lab" start) || { echo "检查并清理 $run"; exit 1; }
python3 "$lab" check "$run"
# 在这里运行隔离客户端
python3 "$lab" stop "$run"
python3 "$lab" reset "$run"  # 可直接对运行中实例执行，删除两端数据、换端口和凭据
python3 "$lab" clean "$run"  # 停止并删除整个实例，包括依赖
```

每次 start 都是新实例。不要并发管理同一目录。启动和重置通过 Basic 和 SigV4 PUT `seed.bin`，check 核对匿名拒绝（401/400）和认证 GET 的完整二进制。服务仅监听 127.0.0.1，明文 HTTP 只供本机合成数据。不要记录、分享或编辑 0700 目录里的 0600 `connections.json`。失败后用启动输出的目录执行 clean。

## Electron 和 GPUI 共用连接参数

仅在独立 HOME、XDG、D-Bus、Secret Service 和 Electron user-data-dir 下使用。每个客户端单独建档，关闭自动同步。Sync & Cloud → Cloud Providers 中按 `webdav` 的 url、username、password、path 设置 Basic；S3 Compatible 填 `s3` 的 endpoint、bucket、region、accessKeyId、secretAccessKey，打开 forcePathStyle，文件夹留空（objectKey 为根目录 netcatty-vault.json）。配置供两端读取或填表，不是用户档案。不要把口令放进命令行。重置后重新配对。

## 2026-12-13 Linux 实窗记录

基线 cf38a6a2，fs.sha256 两项通过，运行普通版 fs-bin（81e55e3b…），未编译。复用 QIS-58 的独立 Xvfb、私有钥匙串与预置连接方法，未测试连接表单或 Electron。每端用相同随机主密钥、不同设备 ID。

1. 每个协议分别在 A 建合成 SSH 主机 Lab-A，解锁后 Sync Status → Sync Now。两端均写入 v1。另建含 Lab-C 的客户端，选择 Cloud wins 后同步，恢复为 Lab-A。比较 vault.json 的 payload，只有 syncedAt 和 syncMeta 不同，hosts 九字段含 UUID 全等。恢复前后远端 SHA-256 不变：WebDAV `11ece1ba35c4235c3c31ea0e52507e9d99ca4507cc3a22f0c7265c6da195f521`，S3 `9c91636d40a6351ed8ea540bad3fd7a73c774fe587f506327b50876736a4c481`。
2. 两端全空客户端点 Sync Now 均阻止空库覆盖，提示用 Download，未验证空库 Download 恢复。
3. WebDAV 将 A 的密文移出 dav，在同路径让另一独立客户端 D 上传 Lab-D v1。沿用 A 的检查点和本地库，将标签改成 Edited-A，再解锁同步。出现 Version conflict detected，双方均 v1，本地仍为 Edited-A，D 的密文 SHA-256 仍为 `3ff97f4bd6847564e4c304afb140d0a15e5862a437731478531dbeed64465b8e`。这是同版分叉检测，不证明同时 PUT 的原子性，未点强制覆盖。

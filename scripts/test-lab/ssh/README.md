# Linux 离线 OpenSSH 回归

在一次性 Linux 开发机上运行。需要 root、可创建网络/挂载/PID 命名空间及挂载 tmpfs 的权限、已有 `/run/sshd` 和 sshd 系统账号。Debian/Ubuntu 依赖 Bash、util-linux、mount、iproute2、openssh-server、openssh-client、zip、unzip、coreutils、diffutils、grep、libc-bin。脚本不安装软件，不需要 Docker。

```bash
lab=scripts/test-lab/ssh/lab.sh
sudo bash "$lab" check
sudo bash "$lab" test
printf 'ready\ntest\nreset\ntest\nstop\n' | sudo bash "$lab" start
```

`check` 真正启动服务并用本轮主机公钥校验 SFTP `pwd`，应返回 `/files`。`start` 也可以在前台逐行输入上述指令。`reset` 清空合成目录并复查连接，`test` 自动重置，生成 65539 字节随机文件和带空格文件名的 CRLF 文本，压缩、上传、列出、下载、解压并逐字节比较。看到 `ZIP roundtrip OK` 表示命令行往返通过，不代表实窗通过。

要同时复跑应用的本地归档冲突和远端文件、嵌套目录覆盖发布，传入可信的 GPUI Rust 测试可执行文件（不是普通应用）及其编译时仓库根：

```bash
sudo bash "$lab" test "$LIBTEST" "$BUILD_ROOT"
```

编译根默认是本仓库，须保留 `app/` 和 `evidence/`，程序放在 `evidence/` 外。脚本仅在私有挂载中遮盖 `evidence/`，以匹配测试内嵌的密钥路径。两项各须显示 `1 passed`，零匹配也会失败。只运行可信程序，命名空间不隔离宿主的所有文件。

每次启动只有私有回环 `127.0.0.1:22222`。临时账号只允许 chroot 内的 SFTP，不提供终端。`stop`、输入结束或出错退出时销毁本轮子进程、挂载、临时账号和密钥。若 unshare 或挂载被拒绝，请换用支持这些权限的开发机，不要改接宿主服务。

## 07.4 权限拒绝与重试

另需 `dbus-run-session`、`gnome-keyring-daemon`、`xvfb-run` 和 `xauth`。复用已核 SHA256 的 Linux `ui-tests` 测试程序，`BUILD_ROOT` 指向编译时 `app/` 的父目录。两者都放在 `/tmp` 外，运行时 `/tmp` 会被私有 tmpfs 遮盖。

```bash
sudo bash scripts/test-lab/ssh/lab.sh permissions "$LIBTEST" "$BUILD_ROOT"
```

只运行 `shell::sftp_chmod::tests::permission_dialog_reads_actual_mode_retries_denial_and_keeps_its_tab`，必须精确命中并通过。远端文件实际为 `04640`，列表故意写成 `0777`，弹窗应读到 `0640`。父目录改为 `0000` 后提交应报错、保留 `0641` 草稿，列表仍为 `0640`。恢复父目录 `0700` 后重试，远端应为 `0641`。再开弹窗并切到新本地标签，弹窗关闭，迟到的应用动作不得改写原文件。此用例使用模拟窗口和回环 OpenSSH，不覆盖普通桌面键盘焦点或批量冲突。

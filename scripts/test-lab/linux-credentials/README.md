# Linux 凭据隔离验收

在专用 Linux amd64 测试机以 root 启动 `run.sh`。仅使用可信的本地构建和 GitHub Release 的 `Netcatty-1.2.{3,4}-linux-amd64.deb`，输入放在 `/tmp` 之外。需要 Node 22、Python 3 + GI/Atspi、Xvfb、xauth、xdotool、xlsatoms、D-Bus、busctl、GNOME Keyring、iproute2、util-linux、dpkg 和两款应用的运行库。先确认有约 3 GiB 临时内存余量。不要直接运行内部脚本。

脚本创建独立的挂载、网络、IPC、PID 空间，只启用回环。先核对发布包 SHA-256，仅在私有 tmpfs 解包并设置包内 Chromium 沙箱辅助程序的权限。遮蔽 `/home`、`/root`、`/run`、`/tmp`、`/dev/shm`，清空环境并降权为 nobody，再启动独立 Xvfb、D-Bus、GNOME Keyring。退出时销毁整个会话。不修改宿主安装、沙箱或钥匙串。不要加 shell 跟踪、CDP 录制或密钥日志。

## 从仓库根目录复跑

主动降级使用 `bash scripts/test-lab/linux-credentials/run.sh "$DEB" "$CANDIDATE" candidate-downgrade "$APP_TEST"`。第四个参数是同版本 `--features ui-tests` 构建报告的应用测试程序。需要 `strace`。两版 deb 分别运行。脚本先由正式版建档，再用普通版 GPUI 导入，调用 Vault 保存接口并重开，最后通过普通版 `--export-electron-vault` 导出。模拟钥匙串不可用、未知集合、发布改名失败及强制中断，再次导出后冷开两次。

直接启动旧版只会读升级前的资料。主动导出前退出两端，保留两份原目录，使用原账户和已解锁的 Netcatty 专属 GNOME 密钥环。普通版执行 `netcatty-gpui --export-electron-vault`，成功后用 `netcatty --user-data-dir="$HOME/Netcatty-Electron-Export"` 打开独立副本。不要将副本覆盖到原目录。已有目标拒绝覆盖。强制中断若只留下隐藏的 `.netcatty-export-*`，保留它并重新运行导出，不把它当成已发布资料。

范围仅为 Vault，不迁移应用设置、历史、云账户和会话。应用锁、未完成的初次导入、未知集合、无法验证的凭据或超出 Chromium 配额时阻断。成功也应保留 GPUI 原资料。普通回退不触发导出。

Linux 仅转换主机内受保护的 TOTP URI，保留自动提交开关和提示匹配规则。未知 TOTP 字段、损坏密文、不支持的 URI 或提示规则都会阻止整批转换。请在原版中修改不支持的规则，退出原版后再重试。用两版正式 deb 分别运行 `bash run.sh "$DEB" "$APP" candidate-totp "$READ"`，核对损坏记录拒绝、首次导入、编辑后重开和显式降级副本的两次回读。此夹具只在隔离环境中比较随机合成数据，不打印密钥或生成验证码，不连接 SSH。

登录时，自定义规则补充内置提示。自定义匹配须同时通过 Rust 原规则和按旧版 ASCII 字符类转换的规则，不保证与 Electron RE2JS 完全等价。例如 `^\D$` 遇到单个全角数字 `３` 时，Electron 1.2.4 和 1.2.3 会自动应答，GPUI 为避免扩大自动发送范围，保留手动输入。锁定资料须先正确授权才会提示规则不支持；取消后不发布部分资料。

**应用锁启用时不要尝试生成降级副本。** 解锁 GPUI 窗口只授权当前会话，不能授权另一个导出进程。退出 GPUI，使用原系统账户启动原版 Electron 原资料，用该资料自己的应用锁密码重新授权。核对原记录后再继续，冷开仍需授权。原资料不含 GPUI 后续编辑；需要这些编辑时，返回 GPUI 用自己的密码解锁。不要复制验证器、删除锁文件或关闭保护。没有原资料或无法授权时停止回退，保留两端资料。

复跑 `bash scripts/test-lab/linux-credentials/run.sh "$DEB" "$CANDIDATE" app-lock`，另需 ImageMagick 和 Tesseract 英文识别。先用未配置锁的合成资料完成首次导入和改名，再分别通过 Electron 原生接口和 GPUI v1 合成验证记录设置不同密码。首开和冷开都检查锁屏、交叉密码拒绝、正确密码授权及各自记录。导出拒绝时两份原档哈希不变，无暂存或发布目录。此测试不验证系统认证或已加锁资料首次导入。

仅导出明确关闭自动启动和自动重连的非活动转发规则。任一开关缺失或开启、规则 ID 重复、目标主机引用失效、端点校验失败或出现未知规则字段时，整批拒绝，不替用户改变授权。隔离测试只把手动规则交给 Electron，首开和冷开逐项核对本地、远程、动态规则，并检查 `listPortForwards()` 为空。测试不启动隧道。

清理前先冷启动核对密码和新增记录，备份需要保留的更改，再退出两端。导出目录可能已成为正在使用的资料，隐藏目录也含敏感数据。逐个确认完整路径、当前账户所有权、非链接、无挂载及无进程使用，只删除确认可弃的那一个副本或中断目录。不要使用通配符，不动两份原资料和密钥环。若报错后目标已存在，先保留并核查，不确定时不要删除。

`baseline` 只验证旧构建拒绝。`candidate` 需要同一次构建的 domain rlib 和相同版本 rustc。以下 `BUILD` 指 Cargo 分层输出的 `target/debug/build`；`DOMAIN` 必须取该次构建的 `--extern netcatty_domain=…`，不要按时间挑文件。`OUT` 为仓库外的私有绝对目录。下列命令不启动 Cargo。

```bash
lab=scripts/test-lab/linux-credentials
bash "$lab/run.sh" "$DEB" "$BASELINE" baseline
args=()
for dir in "$BUILD"/*/*/out; do args+=(-L "dependency=$dir"); done
rustc --edition=2024 "$lab/read.rs" --extern "netcatty_domain=$DOMAIN" "${args[@]}" -o "$OUT/read-native"
bash "$lab/run.sh" "$DEB" "$CANDIDATE" candidate "$OUT/read-native"
```

## 判据和边界

使用已发布 Electron 的 `app://netcatty/` 页面，通过 `credentialsEncrypt` 生成 `enc:v1:` 的 v11 字段，用页面 localStorage API 写合成记录，不直接改 LevelDB。测试指定 `gnome-libsecret`，核对登录集合的 `application=netcatty` 和 `xdg:schema=chrome_libsecret_os_crypt_password_v2`。不按显示名查找，不导出系统密钥。随机 RSA 私钥和口令、跳板密码、svc 身份密码、SOCKS5 代理密码只在内存中比对。svc 只证明身份记录，不代表独立服务账号系统。

缺失密钥引用、截断密文、v10 占位和应用锁标记是注入的负例。另实测断开会话总线、锁定登录集合、重启服务并重新解锁原集合。拒绝须退出 1、不得写两库。锁定不等于人工拒绝授权弹窗。`basic` 如原样返回输入即拒绝落盘，不用明文构造迁移成功的样本。

候选版须在原目录重试后启动，实窗将 jump 改名为 Edited relay，保存并正常关闭，再冷开确认，均退出 0。编辑前、编辑后和冷开后用 `FileVaultStore` 与 `ProfileSecrets` 核对五字段及凭据槽。每次 GPUI 运行前后比对 Electron 源普通文件 SHA-256，扫描隔离 HOME 普通文件的 UTF-8/UTF-16LE 明文标记。扫描不覆盖已删除的短暂文件、编码变体或内存。

最后原版 Electron 冷开，通过 `credentialsDecrypt` 核对原五字段与引用。**这是原库回滚验证**。Linux 快照不向原库写回 GPUI 编辑，不能据此声称降级后可见新名称。未验证实际联网或安装升级。

## KDE 环境不能证明凭据归属

`candidate-kde` 设置 KDE5 会话变量，仍用专用 GNOME Keyring，并显式指定 Electron `gnome-libsecret`。这一路与 `candidate` 都会把合成条目的 application 临时改为其他应用，验证拒绝后恢复；另注入不存在的目标密钥 ID，确认不替换 ID、不写两库，再仅移除测试注入的标记重试。不要删除用户的密钥 ID。失败时新进程通过 `import_desktop_snapshot` 核对 `SecretStore` 错误，普通应用另验退出和源保护。

`kde` 使用 Ubuntu 24.04 amd64 的 `libkf5wallet-bin` 5.115.0、`libqca-qt5-2-plugins` 2.3.8 和依赖。用 `apt-get -s --no-install-recommends install libkf5wallet-bin libqca-qt5-2-plugins` 确认缺包，用 `apt download` 下载可信发行源对应版本，逐包 `dpkg-deb -x "$deb" "$KDE_ROOT"` 到仓库外空目录，不启动宿主服务。需要 `dbus-monitor`、KDE5 英文默认向导布局及同一版读回工具。分别替换两版 DEB：

```bash
bash "$lab/run.sh" "$DEB" "$CANDIDATE" candidate-kde "$OUT/read-native"
bash "$lab/run.sh" "$DEB" "$CANDIDATE" kde "$KDE_ROOT" "$OUT/read-native"
```

两版未指定后端时均观察到同一 kwalletd5 持有两个服务名，Electron 调用 KWallet `writePassword`，锁定后由 Electron 正常解锁再调用 `readPassword`。仅在空白隔离钱包核对条目名称 `Chromium Keys / Chromium Safe Storage`。这个名称不含应用归属。测试和 GPUI 不读取该共享值，不记录 D-Bus 消息体。断总线、锁定、解锁后重试均应安全停止。另在同一服务显式指定 libsecret，观察到 `SearchItems`，两版均返回未保护输入，测试不保存。独立 `ProfileSecrets` 写入探测在该配置下不可用，未生成密钥 ID。不能据此推断所有 KDE 配置或 KWallet 6 的行为。

KDE 6 隔离对照（Ubuntu 26.04 KWallet 6.24.0、Xvfb，未运行完整 Plasma 桌面）：分别核对 `kwalletd6` 和 `ksecretd` 持有 KWallet 和 Secret Service 服务名。两版正式 DEB 默认后端取消空钱包创建后均返回未保护输入，夹具拒绝保存。另将 GNOME Keyring 创建的专属 v11 资料交给空白 KWallet 6，GPUI 仅发起 `OpenSession` 和 `SearchItems`，显示恢复提示并退出，源文件哈希不变，未发布目标库。恢复原 GNOME 密钥环后两版均能冷读五项凭据。拒绝读取和保存的正反对照使用 GNOME Keyring。以上不证明原生 KWallet 6 授权后可迁移；勿据此切换用户后端或访问共享条目。

在独立临时用户、私有总线和全新钱包中，用合成资料分别复核 1.2.4、1.2.3：

- 默认直连：不启动 Electron 或 GPUI，单独调用 `org.kde.KWallet.networkWallet` 即可复现 `kwalletd6` 的 `UnknownInterface`。此时 `ksecretd` 的 `ReadAlias("default")` 返回 `/`，该对象没有 `org.freedesktop.Secret.Collection.Label`，钱包服务报告读取标签失败，仍返回钱包名。创建并解锁集合后，别名指向实际集合，再调用不再报错。两版 Electron 首次均返回未保护输入，夹具拒存；新进程重试仍未产生受保护资料。私有总线禁止 `readPassword`，未观察到 `writePassword`。不能把未能建源归因于该警告，也不能据此判定常规桌面上的 Electron 或 GPUI 有缺陷。默认直连迁移未验收。
- Secret Service：在新钱包上由 `ksecretd` 提供服务，仅对实验 Electron 进程显式指定 `gnome-libsecret`。两版均能生成并冷读受保护资料，GPUI 导入、编辑主机标签、重启后五项凭据均匹配，源文件哈希不变，原版仍能冷读五项。此结果只适用于专属条目，不能推及共享条目或作为切换用户后端的建议。

**默认直连的时序对照。** 在私有 Xvfb 中运行 Plasma 6.6.4 的 KWin 和 plasmashell，核对两者及钱包服务的总线归属。每组使用全新钱包，首次 `open` 创建钱包，创建后固定约 15 秒启动 Electron。1.2.4 的四组结果如下，额外调用由 `busctl` 使用与 Electron 相同的 `sxs` 参数、默认钱包、窗口标识 0 和应用名 `netcatty`。

| 首次调用前额外等待 | 期间不再调用，Electron 第 2 次打开 | 期间额外调用一次，Electron 第 3 次打开 |
| --- | --- | --- |
| 0 秒 | 返回 -1，夹具拒存 | 返回正值，生成受保护资料 |
| 20 秒 | 返回 -1，夹具拒存 | 返回正值，生成受保护资料 |

1.2.3 仅复核了额外等待 0 秒、第三次打开成功这一组。结果支持调用顺序影响建源，单纯延长等待未解决问题。未验证完整桌面登录，也不能据此建议用户反复打开钱包。

**建源成功不代表可迁移。** 两版默认直连写入后，按 Netcatty 专属属性查询均无匹配。GPUI（`52fbd513`）仅调用 `OpenSession` 和 `SearchItems`，显示恢复提示，确认后退出 1；源文件哈希不变，未发布新库，未检出合成明文标记。私有总线始终禁止 `readPassword`，未访问已有共享条目，未验证此路径的 Electron 冷读或成功迁移。

**恢复提示。** 若原账户使用可识别的 Netcatty 专属 Secret Service 条目，请关闭旧版、解锁原密钥环、允许读写，再重启新版。若只有共享 Chromium KWallet 条目，解锁也不能确认归属。关闭提示，用原账户、原钱包和原资料打开原来的官方版本。若不确定后端也先回旧版。不要切换到 basic、清空钱包或新建同名条目。旧版加密备份仍依赖原后端，云同步不覆盖全库，见 [备份边界](../../../research/BACKUP-BOUNDARY.md)。

提示回归还需要 ImageMagick `import` 和 Tesseract 英文数据。在无 Zenity 的隔离 X11 上，`kde`、`candidate` 和 `candidate-kde` 检查凭据失败窗中的两种恢复说明，再按 Esc 或回车，要求退出 1、源文件不变且不发布新库。仅进程退出不能证明用户看到提示。另跑 `bash "$lab/run.sh" "$DEB" "$CANDIDATE" candidate-retry "$OUT/read-native"`，锁定后只重启并解锁同一测试密钥环，检查目标目录未变，再直接重启应用，不注入或删除目标密钥 ID。此处模拟用户重新登录，不代替桌面授权对话框测试。

## 加密备份恢复

另需 ImageMagick 的 convert 和 Tesseract 英文数据。沿用上面的应用和回读程序，每次调用重新隔离 HOME、会话总线和 GNOME Keyring。在本目录运行：

```bash
for deb in "$DEB123" "$DEB124"; do
  for mode in candidate-swap candidate-revoke; do
    bash run.sh "$deb" "$APP" "$mode" "$READ" || exit 1
  done
done
```

官方 Electron 通过 create/list/readVaultBackup 创建并核对两份合成密文。GPUI 在英文 1280×800 设置窗进入 Sync → Status，先取消，再首次确认。swap 在确认框打开后以相同路径、ID 和时间换入另一份密文，不刷新列表；revoke 临时改专用 Secret Service 条目的应用归属，模拟失去访问权，未操作系统授权弹窗。

首次拒绝前不能有本地备份钥。拒绝后对比目录、文件摘要及五项原值，恢复原件或归属后重试，检查一份恢复前副本、有钥时再次拒绝、SIGTERM 后冷开和五项新值。明文检查只覆盖取样时合成资料中的 UTF-8 和 UTF-16LE 标记，不证明不存在瞬时写入。

实验脚本在隔离目录预置保留数 1、浅色、终端字号 23、observer 和一项阻止规则。Electron 备份提供深色、笔记字号 19、auto 和空阻止列表，省略终端字号。重复确认后对比逻辑载荷和首份保护副本摘要；当前候选暂留两份。普通模式在冷开后点选原保护副本，核对五项旧值。最后重开 Electron 回读其原备份，不代表 Electron 能读原生库。

可在第四个参数后传入含 `linux_restored_settings_reader` 的应用测试二进制，冷开后独立读取生效设置，要求退出成功且恰有一项通过。以下两种扩展均在本目录运行：

在仓库根运行 `python3 scripts/dev-linux.py test --offline --print-test-binary` 取得读器路径。助手夹具在调用该读器的子进程环境中设置 `NC_LAB_AGENT=local` 或 `revoked`，分别要求 codex 的提供方、模型、思考档为 `target`、`target-model`、`low` 或三个显式空映射，默认助手均为 `catty`。这项读取不观测外部进程。

```bash
bash run.sh "$DEB" "$APP" candidate-revoke "$READ" "$SETTINGS_TEST" provider
bash run.sh "$DEB" "$APP" candidate-revoke "$READ" "$SETTINGS_TEST" interrupt "$EXIT_APP"
```

provider 由 Electron 单独保护 API 密钥、自定义头和搜索密钥。冷开后以同 ID、不同地址且缺凭据的另一份备份替代旧副本回滚步骤，要求拒绝并保留全部目标内容。读器仅从标准输入接收三项期望值。interrupt 只接受整合线专用测试构建：普通应用先导入，测试应用在提交后、界面处理成功前退出 73，普通应用冷开并重试。常规重复确认不算回执丢失。

### Linux 首次导入已锁定的 Electron 资料

先退出 Electron。仅支持可识别的纯密码应用锁。GPUI 要求重新输入 Electron 应用密码，取消或错密不会创建资料副本。系统解锁、未知格式或锁记录变化会阻止导入，请保留两端资料，不要删除锁文件。导入保留密码验证记录和超时，关闭自动转发；关闭并重新打开 GPUI 后须独立解锁，不继承 Electron 会话。

分别用 1.2.4 和 1.2.3 正式 deb、普通构建及配套读器，在隔离环境中运行（另需 strace、ImageMagick、Tesseract 英文数据）：

```bash
bash run.sh "$DEB" "$APP" candidate-locked-import "$READ"
bash run.sh "$DEB" "$APP" candidate-locked-interrupt "$READ"
```

第一组检查取消、错密、重试及授权前的画面和网络调用。第二组在 Vault 发布后、设置发布前中断进程。两组均检查重开时的应用锁、三台主机及引用、五项凭据、源资料完整性和命令行导出拒绝。

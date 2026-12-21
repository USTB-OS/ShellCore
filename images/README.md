# 初赛镜像

同一架构的 musl 和 glibc 任务共享一份比赛盘。镜像文件由 Git 忽略，仓库只保存管理脚本、版本号和校验清单。自建用户程序的测试盘仍在 `tests/build/`。

## 获取和校验

在仓库根目录运行。需要 curl、xz、gzip、sha256sum 和 GNU Make。

```sh
make download-images                 # 准备两个架构
make download-images IMAGE_ARCH=rv   # 仅准备 RISC-V
make verify-images                   # 校验两个 raw 文件及存在的 xz 包
make verify-images IMAGE_ARCH=la
```

默认使用 [VERSION](VERSION) 中的标签，下载地址格式为
`https://github.com/via-crucis462/ShellCore/releases/download/<标签>/sdcard-<rv或la>.img.xz`。
首次发布前请直接将比赛方提供的压缩包或 raw 文件放在本目录，或者配置可用的镜像源。每个 raw 文件占 4 GiB，解压两份时请预留约 9 GiB。

| 文件 | 用途 |
| --- | --- |
| `sdcard-rv.img.xz`、`sdcard-la.img.xz` | 发布和缓存 |
| `sdcard-rv.img`、`sdcard-la.img` | QEMU 测试盘 |
| [SHA256SUMS](SHA256SUMS) | 两份压缩包和解压后磁盘的 SHA-256 |

脚本优先校验已有 raw 文件，缺失时依次查找同名 .xz、.gz 文件，再尝试 HTTPS 下载。xz 包在解压前校验，所有来源生成的 raw 文件都必须匹配清单。新文件校验成功才移入目标路径。校验失败时请先备份并移走错误文件，再重新执行下载。不会自动覆盖已有磁盘。

- `IMAGE_BASE_URL` 可指定含两个压缩包的镜像目录，`RV_IMAGE_URL` 和 `LA_IMAGE_URL` 可分别指定 HTTPS 直链。直链优先，内容可为 xz、gzip 或 raw。自定义来源仍须匹配当前版本的校验值。
- `RV_IMAGE` 和 `LA_IMAGE` 指定本地 raw 路径。默认优先读取本目录，兼容仓库根目录旧版 raw 文件。使用只读挂载时请直接挂载 raw 文件，解压缩需要目标目录可写。
- GitHub Actions 和 GitLab CI 按架构、版本和校验清单缓存 .xz 包。缓存恢复后仍会校验。不要把不允许共享的文件放入公开仓库的 CI 缓存。

## 发布和更新

确认允许分发后，在拥有仓库发布权限的环境执行。首次发布使用当前版本和清单。更新版本时先将新文件放在本目录，核对来源后更新版本号和哈希值。

```sh
# 仅在切换到新版本时执行以下两行
printf '%s\n' test-images-v2 > images/VERSION
(cd images && sha256sum sdcard-rv.img sdcard-rv.img.xz sdcard-la.img sdcard-la.img.xz > SHA256SUMS)
```

将版本、校验清单和脚本提交并推送到 GitHub 后，使用已登录的 GitHub CLI 执行以下命令。

```sh
make verify-images
make release-images
```

发布命令核对两份 .xz 包后，在当前仓库的 HEAD 上创建对应标签的 Release，上传两份 .xz 和 SHA256SUMS。不会上传 raw、其他 .gz 文件或自建测试盘，也不会替换已有同名 Release。普通下载、校验和 CI 都不会发布文件。

# cosh 个人发行版

[English](README.md)

这个渠道由 [casparant/anolisa](https://github.com/casparant/anolisa) 维护，支持 agy 原生会话和 `/harness` 热切换。上游版本号保持不变，个人版使用独立标签，例如 `cosh-caspar-v0.31.0-1`。

## 安装

macOS 和 Linux 需要 Bash、curl 和 Python 3.9 或更新版本。请使用普通用户安装。核对个人预发布版的源码后，下载管理器和校验清单。

```bash
tag=cosh-caspar-v0.31.0-1
base="https://github.com/casparant/anolisa/releases/download/$tag"
curl -fLO "$base/coshctl"
curl -fLO "$base/SHA256SUMS"
grep '  coshctl$' SHA256SUMS | shasum -a 256 -c -
python3 coshctl install --version 0.31.0-caspar.1
export PATH="$HOME/.local/bin:$PATH"
coshctl status
cosh --version
```

校验清单与安装包来自同一发行版，能发现损坏的下载文件，不能独立验证发布者身份。macOS 包未公证。若需本机构建，请安装 Rust stable 和系统开发工具，使用与发行版相同的干净源码。

```bash
git clone --depth 1 --branch "$tag" https://github.com/casparant/anolisa.git cosh-source
python3 coshctl install --version 0.31.0-caspar.1 --source "$PWD/cosh-source"
```

源码模式在版本目录内编译四个 Rust 程序，从发行包安装启动脚本、管理器和静态资源。安装成功后可移除源码。

## 升级与回滚

```bash
coshctl upgrade
coshctl list
coshctl rollback
coshctl rollback 0.31.0-caspar.1
```

升级会从最近 100 个 GitHub 发行版中选择适配本机的最高个人版本。源码升级前先检出新标签，再运行 `coshctl upgrade --source /path/to/checkout`。离线时用 `--archive 文件路径` 替代 `--version 版本号`，确保同目录有匹配的 `SHA256SUMS`。修订号 0 仅用于本地回退。

默认版本目录为 `~/.local/opt/cosh-caspar/versions`。管理器会检查文件并试运行启动器和 Gateway，再切换 `current`。新开的终端使用新版本，已有进程继续运行。回滚不需要网络，不更改配置、会话、登录 Shell 或系统服务。请保留正在使用的旧版本。可统一设置 `COSHCTL_PREFIX` 更改用户安装前缀。管理器不会覆盖其他来源的同名命令。

## 发布

`main` 用来同步上游，`personal/cosh-next` 用于验证，`personal/cosh` 表示稳定版本。使用 Python 3.11 或更新版本，按照[英文维护步骤](README.md#maintain-the-channel)构建候选包、快进稳定分支并推送新标签。工作流只在个人 Fork 中执行，macOS 和 Linux 的 ARM64、x86_64 四个构建和启动测试都成功后才会发布。修复源码后应使用新修订号，不移动已发布的标签。

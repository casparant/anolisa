# cosh 个人发行版

[English](README.md)

用 [casparant/anolisa](https://github.com/casparant/anolisa) 的 ANOLISA CLI 管理 `cosh-ng` 组件，运行 `cosh` 进入终端。个人版支持 agy 原生会话和 `/harness` 热切换。

## 安装到当前用户目录

个人分支的 CLI 支持按组件指定软件源和显式回滚。请用普通用户安装，先检查 `~/.local/bin`，备份已有的同名命令。macOS 二进制尚未公证。校验清单和安装包来自同一发布页，可用于检查下载是否完整。

```bash
tag=cosh-caspar-v0.31.0-2
base="https://github.com/casparant/anolisa/releases/download/$tag"
case "$(uname -s)" in Darwin) os=macos ;; Linux) os=linux ;; esac
case "$(uname -m)" in arm64|aarch64) arch=aarch64 ;; x86_64) arch=x86_64 ;; esac
file="anolisa-$os-$arch.tar.gz"
(
  set -e
  tmp=$(mktemp -d)
  cd "$tmp"
  curl -fLO "$base/$file"
  curl -fLO "$base/SHA256SUMS"
  awk -v f="$file" '$2 == f' SHA256SUMS | shasum -a 256 -c -
  mkdir -p "$HOME/.local/bin"
  tar -xzf "$file" -C "$HOME/.local/bin" anolisa
)
export PATH="$HOME/.local/bin:$PATH"
anolisa rollback --help
```

首次使用可先运行 `anolisa list` 初始化配置。在 `~/.config/anolisa/repo.toml` 中保留原有的后端配置和默认的 raw 后端，追加以下内容。单次安装时指定的 `--repo` 优先。

```toml
[raw_sources]
cosh-ng = "https://raw.githubusercontent.com/casparant/anolisa/cosh-caspar-index/v1"
```

```bash
anolisa install cosh-ng
anolisa status cosh-ng
anolisa doctor cosh-ng
cosh --version
cosh agent list
```

## 版本管理

按需选择一条命令。回滚默认选择低于当前版本的最高兼容版本，需要能访问索引和安装包。回滚只替换组件文件，保留会话和 Harness 设置。

```bash
anolisa update cosh-ng
anolisa --dry-run rollback cosh-ng
anolisa rollback cosh-ng
anolisa rollback cosh-ng --to 0.31.0-caspar.1
anolisa uninstall cosh-ng
```

更新 CLI 本身时使用个人分支的发布包。上游 `anolisa update self` 渠道不含个人分支的扩展。

## 发布

先把上游改动同步到 `personal/cosh-next`，验证通过后将 `personal/cosh` 快进到候选提交。推送新标签，例如 `cosh-caspar-v0.31.0-3` 对应 `0.31.0-caspar.3`。工作流为 macOS 和 Linux 的 aarch64、x86_64 构建并测试 CLI 和 raw 包。发布预发布版后，工作流会把安装包地址和 SHA-256 追加到 `cosh-caspar-index` 分支。保留历史条目和安装包供回滚使用。

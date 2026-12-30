# 发布前审计

本审计针对 **UnboundView VI v0.1.0** 的公开仓库快照和 GitHub Release 资产。

## 范围

- 仓库内准备提交的内容：源码、清单、脚本、工作流、文档、品牌资产、字体和 vendored SDK。
- GitHub Release 资产：`unboundview-vi-v0.1.0.zip` 及 `SHA256SUMS`。
- **不包含** `target/` 和 `dist/` 等生成目录（已由 `.gitignore` 排除）。
- 制作过程中使用的旧项目目录、旧品牌资产和旧本地构建不在此仓库内，也不在上传范围内。上传时只对 `unboundview-vi/` 执行 git 操作。
- 第三方内容（`vendor/pengvin-mod`、字体文件）按上游原样保留，不在本审计中重新审查其上游历史。

## 检查结果

| 检查项 | 结果 |
| --- | --- |
| 凭据、API 令牌、GitHub 令牌、私钥 | 未发现 |
| 本机绝对路径、用户目录、构建机路径 | 未发现 |
| 操作系统用户名、旧发行组名、旧本地标识 | 未发现 |
| 旧项目名和旧品牌名 | 未发现；仅保留 “free camera” 这类通用技术描述、GitHub 主题标签 `freecam` 以及新的 UnboundView VI 名称 |
| 游戏可执行文件、游戏数据、游戏音频或截图 | 未包含 |
| 构建产物或本地发布产物被版本控制跟踪 | 否；`target/` 和 `dist/` 已忽略 |
| 调试信息、符号表、调试编译路径 | 发布 `.so` 未包含 `.debug` 节，已剥离符号；只保留宿主所需的动态入口符号 |
| Release 压缩包路径穿越或多余文件 | 压缩包内只有 `unboundview-vi/` 下的白名单文件 |
| 发布包的许可证与第三方声明 | 已包含 GNU GPL v3 文本、PengVIn SDK 的 MIT 文本、字体的 OFL 文本和 `THIRD_PARTY.md` |

第三方 SDK 的文档和头文件中包含关于本机回环监听地址的说明文字；这是公开的 API 文档，不含凭据或本机路径。

## 已执行的检查

- 对仓库可提交文本执行了敏感凭据模式、绝对路径、旧名称和旧品牌名的搜索。
- 对发布共享库执行字符串扫描，确认不含本机路径、旧名称或调试路径；使用 `readelf` 确认没有调试节，并且 `pengvin_mod_entry` 作为动态符号保留。
- 解压并列出 Release ZIP，核对文件名、目录层级和授权文本。
- 使用 `pengvin-mod check` 检查发布共享库，宿主可解析原生模组入口。
- 运行 `cargo test --release --locked`，全部单元测试通过。
- 运行 `tools/verify_title.py`，目标标题构建返回 `result: compatible`。
- 校验 `Cargo.toml`、`mod.toml` 和 vendored SDK 清单的 TOML 语法。
- 人工检查 CI 和 Release 工作流；准备环境没有 YAML 解析器，因此未做自动 YAML 校验。

## 有意保留的公开信息

- 标题构建的 PE 时间戳、函数 RVA 和校验字节是模组兼容性所需的公开常量，不含密钥或个人信息。
- 设计文档解释内部实现与偏移，用于维护和兼容性验证。
- 项目署名和许可证是刻意保留的发布信息。

## 尚未完成的事项

- **实机运行验证**：准备环境没有可运行标题的图形会话。测试清单见 [testing.md](testing.md)。
- **Git 提交与上传**：准备环境未配置 git 身份，也没有 GitHub CLI；仓库尚未初始化、提交或推送。操作步骤见 [PUBLISHING.md](PUBLISHING.md)。
- **提交历史审计**：当前还没有提交历史；本审计对应首次发布快照。首次提交后如需变更，请在新提交中继续审查。

## 发布前复验命令

```sh
cd unboundview-vi
cargo test --release --locked
./scripts/build.sh
python3 tools/verify_title.py /path/to/game_scarlett_master.exe
unzip -l dist/unboundview-vi-v0.1.0.zip
(cd dist && sha256sum -c SHA256SUMS)
```

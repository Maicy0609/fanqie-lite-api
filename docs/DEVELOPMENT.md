# 开发流程与提交规范

> 生效基线：`baseline-2026-12-12`，指向 `4a4478b`（2026-12-12 的 `master` tip）。
> 本文件是**第一份**按此流程提交的变更；此前的 48 个提交不在本流程约束内，
> 历史不做重写。

## 铁律

**① 未经允许，禁止向 `master` 分支合并或提交。**

`master` 只接受"经批准后的合并"。任何情况下都不允许直接
`git commit` / `git push` 到 `master`，包括"只是改一行文档"。

## 标准流程

### 1. 新建分支，按标准命名

| 类型 | 命名 | 例 |
|---|---|---|
| 新功能 | `feat/<描述>` | `feat/newfeature` |
| 缺陷修复 | `fix/<描述>` | `fix/ui-bug` |
| 文档 | `docs/<描述>` | `docs/operations-runbook` |
| 构建/CI/工具链 | `chore/<描述>` | `chore/toolchain-pin` |
| 重构 | `refactor/<描述>` | `refactor/tech-debt` |

从 `master` 当前 tip 切出，不要从旧分支或 tag 切。

### 2. 在分支上完成开发

- 一次只做一件事；发现别的问题就另开分支，不要顺手塞进来
- 不要改与本次目的无关的文件（格式化、顺手重命名都算）
- 涉及与上游 `11f463a9` 逐字节一致的文件时，先跑
  `python scripts/check_upstream_blobs.py` 确认没有误改

### 3. 通过全部检查才提交

**门禁（全部必须通过）：**

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo audit
cargo test --workspace --locked
python scripts/check_api_doc.py
python scripts/check_upstream_blobs.py
cd clients/python && python -m unittest
```

`cargo audit` 读已提交的 `Cargo.lock` 对照 RustSec advisory 库：已知漏洞必须处理
（升级依赖或在 `.cargo/audit.toml` 里逐条登记忽略理由），unmaintained/yanked 等警告
不阻塞提交但应在提交说明里提及。CI 里 audit 工具版本钉死（升级需单独提交说明），
且每周定时只跑 audit 一道，防新 advisory 在无人推送时悄悄命中锁定版本。

涉及真二进制、HTTP 外壳、部署或发布时再加 e2e；涉及 Dockerfile/compose 时再跑容器
构建与 smoke。CI 固定包含 e2e 与 image job，本地纯文档修正可说明未跑这两项的原因。

```bash
python clients/python/e2e.py --binary target/debug/fqapi-server
# Windows: --binary target/debug/fqapi-server.exe
```

**代码风格检查**：除 `clippy -D warnings` 外，提交前自查一遍 diff ——
注释是否解释了"为什么"而不是"是什么"、是否有遗留的调试输出、
新增配置项是否进了 `--help` 与环境变量清单。

**Agent 交叉检查**：提交前由另一个 Agent 复核本次 diff。
交叉检查要给出具体结论（哪一行、什么问题），不是"看起来没问题"。
交叉检查提出的问题必须处理或明确说明为什么不处理。

### 4. 清理提交

合并多余、不必单独存在的提交，保持时间线干净：

- **纯修补**（补上一个提交漏掉的东西，如 `--help` 文本）应并入它修补的那个提交
- **对上一个提交的事实更正**应并入被更正的提交，不让错误结论留在历史里
- 同一份文档的增量步骤可以合并
- **发布提交、带 tag 的提交、按批次登记的提交不要合并** ——
  它们各自对应外部可引用的锚点

清理后必须验证：`git diff <清理前 tip> <清理后 tip>` 为空
（合并提交只改历史，不改任何文件内容）。

**历史重写需要维护者单独批准**，不属于日常流程。

### 5. 经批准后合并 `master`

- 由维护者明确批准后才合并
- 合并后 `master` 的 tip 必须能通过全部门禁
- 需要覆盖 `master`（重写历史）时，用 `--force-with-lease`，并提前说明影响

### 6. 清理分支与多余 tag

- 合并后删除已合并的分支（本地与远端）
- 删除临时保底 tag（如 `pre-cleanup-*`），确认无误后再删
- 不要留指向孤儿提交的 tag
- 发布 tag（`v0.1.0` / `v0.2.0`）与基线 tag（`baseline-*`）保留

## 本仓库的额外约束

- **上游已冻结**：`11f463a9` 是最后一份含 Rust 源码的上游提交。
  `scripts/upstream-baseline.json` 钉住与它逐字节一致的 96 个文件；
  改动这些文件属于"引入偏离"，必须在 `docs/UPSTREAM.md` §3.3 登记。
- **新增 `src/` / `tests/` / `testdata/` 下的文件**会被一致性检查判为"未登记"，
  必须有意识地归类。重新生成基线需要维护者保存的本地 `11f463a9` 快照，公开上游
  已无 `rust/` 可 clone：
  `python scripts/gen_upstream_baseline.py --upstream <本地快照>`
- **工具链钉在 1.100.1**，三处必须同步：`rust-toolchain.toml`、
  `Dockerfile` 的 `FROM`、`ci.yml` 的 `toolchain:` 输入
- **`docs/UPSTREAM.md` 是偏离登记的唯一权威**；改了行为却没登记的提交视为未完成

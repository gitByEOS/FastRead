# Mili-TTS 验证记录

## 本轮实际执行

| 验证 | 结果 |
| --- | --- |
| `npm run build` | 通过 |
| `cargo test --manifest-path src-tauri/Cargo.toml` | 10 通过，2 忽略（真实模型与 Edge 联网） |
| `cargo test --release --manifest-path src-tauri/Cargo.toml real_model_all_voices_and_speeds -- --ignored --nocapture` | 三音色 × 1/2/3 倍速共 9 次真实合成通过，24 kHz、非空、有限采样、无超过满幅 |
| `bash tools/download_mili.sh` 重跑 | 四权重 SHA-256 通过，已有文件不联网下载 |
| `bash -n tools/download_mili.sh tools/build.sh tools/check.sh` | 通过 |
| `git diff --check`（暂存前，仅既有跟踪文件） | 通过；不覆盖当时未跟踪新增文件 |
| `git diff --cached --check`（全28项） | OpenCC 许可证原文末尾空行导致失败，保留上游原文，不冒充全范围通过 |
| `npm run tauri build -- --bundles app` | macOS x86_64 App 构建通过 |
| App 包内逐一验证四权重哈希与授权文件 | 通过，App 约 26 MiB |
| `cargo clippy --all-targets` | 通过但保留既有 gec.rs 数字分组与 selection.rs 多余 return 告警 |
| `cargo clippy --all-targets -- -D warnings` | 既有告警导致失败；没有把它写成通过 |
| 优菈外置程序验证真实默认设备停止/立即重读 | 优菈测得停止 58ms；主会话重跑停止 62ms，新播放回调一次且 392ms 完成；使用静音 PCM，不代表人耳音质验证 |

真实合成同文：今天是2026年12月30日，一行人去银行，支付了12.5元

| 音色 | 1 倍秒数 | 2 倍秒数 | 3 倍秒数 |
| --- | --- | --- | --- |
| 苏晴 | 6.09 | 3.00 | 1.97 |
| 林溪 | 6.58 | 3.29 | 2.19 |
| 陆川 | 5.65 | 2.83 | 1.85 |

## bad-solution 五维反思

| 维度 / 反思 | 改前失败链 | 本次最小替代 |
| --- | --- | --- |
| 路径规划：能否逐段定位 | 替换GGUF却仍走sherpa → 无法创建引擎 → 离线朗读失败 | 固定权重 → 校验 → 中文前端 → Mili → PCM，开发与打包资源位置显式指定 |
| 模块职责：谁负责音色 | 前端传完整Edge名称、快捷键传key → 不同入口参数分叉 → 音色不一致 | 前端只传key，Edge映射在后端，离线音色由后端返回 |
| 拓展性：是否增加重复配置 | 下载器和加载器各存哈希 → 更新漏项 → 合法模型被拒 | tools/mili-models.sha256 为下载与运行时共同清单 |
| 技术决策：是否匹配桌面端 | 引入Python/浏览器推理 → 运行环境膨胀 → 快捷朗读与打包变复杂 | 原生Rust调用，Q8与神经前端实测，复用rodio |
| 项目污染：是否留下旧路径 | 删除VITS模块却保留资源/CI → 打包缺文件 → 发布失败 | 同步删除旧下载与Windows sherpa链接配置，替换CI和授权资源 |

## 未覆盖
- Windows / Linux 安装包实际运行与跨平台实机构建
- 人耳自然度和高倍速可懂度
- 系统辅助功能授权、全局快捷键与真实设备交互
- Edge 联网语音回归

## 优菈首轮问题与修正

| 问题 | 修正与证据 |
| --- | --- |
| 模型仓库 NOTICE 不包含固定源码的 tiny-voca 署名 | `licenses/mili-NOTICE` 改用 caba999 固定源码原文；原模型声明独立保存为 `licenses/mili-model-NOTICE` |
| 包内声明需同步 | 已重建 App，双份 NOTICE 与仓库逐字校验一致 |

## 放行状态
优菈最终判定 Pass；署名缺陷已修复，播放中停止与设备重启、28项完整改动范围已销账；25个现存文件 SHA-256 与3项删除状态一致，未发现新增待修事实

主会话已独立重跑范围核验及真实设备停止/重读验证；代码未在放行后变更，仅更新本计划与验收状态记录；完整 Tauri 事件链、跨平台实机与人耳音质仍属于上述未覆盖，不冒充已验证

本次放行以基线 `67fb52873c09c3fc6dcd2eb79a677cf52b9ebd4d` 的 `feat/mili-tts` 分支为对象，提交后等待 eos 验收

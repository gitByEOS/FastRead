# 第三方组件与模型声明

FastRead 源码采用 MIT；以下第三方许可独立适用，随安装包保留原文

| 组件 | 固定版本 | 许可与用途 |
| --- | --- | --- |
| Mili-TTS / zh_frontend | `caba9999f543fb6357173fa67f1e19a4b54a4a88` | Apache-2.0，中文文本前端 |
| Mili-TTS 三音色与多音字 Q8_0 模型 | Hugging Face `5e3e9c79d4d21f04d1265e3c804919a327c05246` | Apache-2.0，苏晴、林溪、陆川与 mili-yomi-zh |
| chibi-core / chibi-tts | `025bf301ebbef8c6393328d8d6e7eb2060763461` | Apache-2.0 / MIT 上游声明，GGUF 推理 |

原始许可证及署名见 `licenses/mili-LICENSE`、`licenses/mili-NOTICE`（固定代码版本）、`licenses/mili-model-NOTICE`（固定模型版本）、`licenses/chibi-LICENSE`、`licenses/chibi-NOTICE`

中文词典、分词与繁简转换来源包括 jieba-rs、pinyin-data、phrase-pinyin-data（MIT）与 OpenCC（Apache-2.0），其原文与署名见 `licenses/`；训练资料与工具来源按 Mili 官方 NOTICE 保留，包括 AISHELL-3、Qwen3-TTS、CPP、Wikipedia Chinese（CC-BY-SA-4.0）及 Montreal Forced Aligner

仅打包四个推理权重，不打包训练集、训练检查点或样本录音

模型来源：https://huggingface.co/kevinzhow/mili-tts

前端来源：https://github.com/kevinzhow/mili-tts

运行时来源：https://github.com/kevinzhow/chibi_tts_flutter

Edge 在线语音需遵守微软相关服务条款，朗读文字会发送到微软服务；Mili 离线语音不向外部服务发送文字

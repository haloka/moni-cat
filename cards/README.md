# 单词卡词库

墨霓「学单词」用的卡片。程序内置一份，平时也会从这个目录更新。

| 文件 | 内容 |
|---|---|
| `ja-n3.tsv` `ja-n2.tsv` `ja-n1.tsv` | 日语，按 JLPT 分级 |
| `en-1.tsv` | 英语：中考、高考 |
| `en-2.tsv` | 英语：四级、六级 |
| `en-3.tsv` | 英语：托福、雅思 |
| `en-4.tsv` | 英语：GRE |
| `models.tsv` | AI 设置里可以选的模型，每家第一个是预设，挑最省钱的 |

每行一张卡，用 Tab 隔开：`word`（单词）、`reading`（假名或音标，可空）、`example`（例句）、`source`（例句在 Tatoeba 的编号，网址是 `https://tatoeba.org/sentences/show/编号`）。

JLPT 官方不公布词汇表，这里的分级是民间整理的，只供参考。

## 来源和授权

这个目录里的数据不适用程序的授权，按各来源的条款使用：

- 日语单词和分级：Jonathan Waller 的 [JLPT Resources](https://www.tanos.co.uk/jlpt/)（CC BY），经 [open-anki-jlpt-decks](https://github.com/jamsinclair/open-anki-jlpt-decks)（MIT）整理。
- 英语单词、音标和考试标签：[ECDICT](https://github.com/skywind3000/ECDICT)（MIT）。
- 例句：[Tatoeba](https://tatoeba.org/)，以 [CC BY 2.0 FR](https://creativecommons.org/licenses/by/2.0/fr/) 发布。

做过的改动：挑选词条，去掉重复和找不到例句的单词，给每个单词配一句例句，统一音标写法。重新生成的方法见 `build.py`。

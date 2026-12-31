//! 用户自带 token 的 AI 解释：请求怎么写、回复怎么读、用哪种讲法，不碰网络和钥匙圈。
//!
//! token 从来不经过这里的文件：各平台存在系统的钥匙圈里，发请求时才交给 `request`。

use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;

use serde_json::{Value, json};

use crate::cards::{Card, ONLINE, Speech, read, table, write};
use crate::text::{Lang, Text};

/// 一个问题最多几个字。
pub const LONGEST_QUESTION: usize = 500;
/// 追问时带上最近几句，再早的不带，免得越聊越贵。
const REMEMBERED: usize = 12;
/// 内置的讲法有几种；再加一种自己写的。
pub const STYLES: usize = 4;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Provider {
    #[default]
    Google,
    OpenAi,
}

impl Provider {
    pub const ALL: [Self; 2] = [Self::Google, Self::OpenAi];

    pub const fn code(self) -> &'static str {
        match self {
            Self::Google => "google",
            Self::OpenAi => "openai",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Google => "Google Gemini",
            Self::OpenAi => "OpenAI GPT",
        }
    }

    /// 申请 token 的网页。
    pub const fn key_page(self) -> &'static str {
        match self {
            Self::Google => "https://aistudio.google.com/apikey",
            Self::OpenAi => "https://platform.openai.com/api-keys",
        }
    }

    /// 从 `cards/models.tsv` 里找这家的模型，第一个是预设，挑最省钱的。换代时改那个文件就行，不用更新程序。
    pub fn models(self, list: &str) -> Vec<Model> {
        let Some(rows) = table(list, ["word", "model", "name"]) else {
            return Vec::new();
        };
        rows.filter(|row| row[0] == self.code())
            // 编号会放进网址里。
            .filter(|[_, id, _]| {
                !id.is_empty()
                    && id
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b))
            })
            .map(|[_, id, name]| Model {
                id: id.to_owned(),
                name: if name.is_empty() { id } else { name }.to_owned(),
            })
            .collect()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Model {
    pub id: String,
    pub name: String,
}

/// 下载来的模型表能不能用：每一家都得有。
pub fn is_model_list(text: &str) -> bool {
    Provider::ALL.iter().all(|p| !p.models(text).is_empty())
}

/// 模型表在线上的位置。
pub fn models_url() -> String {
    format!("{ONLINE}/models.tsv")
}

/// 程序内置的模型表。
pub const MODELS: &str = include_str!("../../../cards/models.tsv");

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Who {
    User,
    Ai,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Turn {
    pub who: Who,
    pub text: String,
}

/// 一次要发出去的请求，都是 POST。
#[derive(Debug)]
pub struct Request {
    pub url: String,
    pub headers: Vec<(&'static str, String)>,
    pub body: String,
}

pub fn request(
    provider: Provider,
    model: &str,
    key: &str,
    system: &str,
    turns: &[Turn],
) -> Request {
    match provider {
        Provider::Google => {
            let contents: Vec<Value> = turns
                .iter()
                .map(|t| {
                    let role = if t.who == Who::User { "user" } else { "model" };
                    json!({"role": role, "parts": [{"text": t.text}]})
                })
                .collect();
            Request {
                url: format!(
                    "https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent"
                ),
                headers: vec![("x-goog-api-key", key.to_owned())],
                body: json!({
                    "systemInstruction": {"parts": [{"text": system}]},
                    "contents": contents,
                })
                .to_string(),
            }
        }
        Provider::OpenAi => {
            let input: Vec<Value> = turns
                .iter()
                .map(|t| {
                    let role = if t.who == Who::User {
                        "user"
                    } else {
                        "assistant"
                    };
                    json!({"role": role, "content": t.text})
                })
                .collect();
            Request {
                url: "https://api.openai.com/v1/responses".to_owned(),
                headers: vec![("Authorization", format!("Bearer {key}"))],
                body: json!({
                    "model": model,
                    "instructions": system,
                    "input": input,
                    "reasoning": {"effort": "low"},
                    "store": false,
                })
                .to_string(),
            }
        }
    }
}

/// 为什么没有答案。
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Trouble {
    /// 还没绑定，或者钥匙圈不让读。
    NoKey,
    BadKey,
    /// 额度用完或者问得太快。
    Quota,
    Network,
    /// 对方说的原因。
    Other(String),
}

impl Trouble {
    pub fn message(&self, t: &Text) -> String {
        match self {
            Self::NoKey => t.ai_no_key.to_owned(),
            Self::BadKey => t.ai_bad_key.to_owned(),
            Self::Quota => t.ai_quota.to_owned(),
            Self::Network => t.ai_network.to_owned(),
            Self::Other(why) => format!("{}: {why}", t.ai_failed),
        }
    }
}

/// 读回复：状态码和正文。
pub fn reply(provider: Provider, status: u16, body: &str) -> Result<String, Trouble> {
    let value: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    if !(200..300).contains(&status) {
        let why = value["error"]["message"].as_str().unwrap_or_default();
        // Google 对错的 token 回 400，要看原因。
        let bad_key = status == 401
            || body.contains("API_KEY_INVALID")
            || value["error"]["code"] == "invalid_api_key";
        return Err(if bad_key {
            Trouble::BadKey
        } else if status == 429 {
            Trouble::Quota
        } else {
            let why: String = why.chars().take(160).collect();
            Trouble::Other(format!("{status} {why}").trim().to_owned())
        });
    }
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let parts: Vec<String> = match provider {
        Provider::Google => list(&value["candidates"][0]["content"]["parts"])
            .iter()
            // 思考过程不是答案。
            .filter(|p| p["thought"] != true)
            .filter_map(|p| p["text"].as_str().map(str::to_owned))
            .collect(),
        Provider::OpenAi => list(&value["output"])
            .iter()
            .filter(|o| o["type"] == "message")
            .flat_map(|o| list(&o["content"]))
            .filter_map(|c| {
                let text = c["text"].as_str().or_else(|| c["refusal"].as_str());
                text.map(str::to_owned)
            })
            .collect(),
    };
    let text = parts.concat().trim().to_owned();
    if text.is_empty() {
        let why = value["candidates"][0]["finishReason"]
            .as_str()
            .or_else(|| value["promptFeedback"]["blockReason"].as_str())
            .or_else(|| value["incomplete_details"]["reason"].as_str())
            .unwrap_or("empty");
        return Err(Trouble::Other(why.to_owned()));
    }
    Ok(text)
}

/// 用户的选择。`style` 等于 `STYLES` 时用自己写的 `custom`。
#[derive(Debug)]
pub struct Settings {
    path: PathBuf,
    pub provider: Provider,
    /// 哪几家绑定过 token，顺序同 `Provider::ALL`。
    pub bound: [bool; 2],
    /// 每家选了哪个模型，空的就是预设。
    pub models: [String; 2],
    pub style: usize,
    pub custom: String,
    /// 卡片下面的讲解方式收起来了。
    pub folded: bool,
}

impl Settings {
    pub fn open(path: PathBuf) -> io::Result<Self> {
        let text = read(&path)?;
        let v: Value = if text.is_empty() {
            Value::Null
        } else {
            serde_json::from_str(&text)?
        };
        let provider = Provider::ALL
            .into_iter()
            .find(|p| v["provider"] == p.code());
        Ok(Self {
            path,
            provider: provider.unwrap_or_default(),
            bound: Provider::ALL.map(|p| v["bound"][p.code()] == true),
            models: Provider::ALL.map(|p| {
                v["models"][p.code()]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned()
            }),
            style: v["style"]
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .filter(|n| *n <= STYLES)
                .unwrap_or(0),
            folded: v["folded"] == true,
            custom: v["custom"].as_str().unwrap_or_default().to_owned(),
        })
    }

    pub fn save(&self) -> io::Result<()> {
        let bound: BTreeMap<&str, bool> =
            std::iter::zip(Provider::ALL.map(Provider::code), self.bound).collect();
        let models: BTreeMap<&str, &String> =
            std::iter::zip(Provider::ALL.map(Provider::code), &self.models).collect();
        let v = json!({
            "models": models,
            "provider": self.provider.code(),
            "bound": bound,
            "style": self.style,
            "custom": self.custom,
            "folded": self.folded,
        });
        write(&self.path, &format!("{v:#}\n"))
    }

    pub fn is_bound(&self) -> bool {
        self.bound[self.provider as usize]
    }

    /// 现在用的模型；选过的已经下架就回到预设。
    pub fn model(&self, list: &str) -> Option<String> {
        let models = self.provider.models(list);
        let chosen = &self.models[self.provider as usize];
        models
            .iter()
            .find(|m| m.id == *chosen)
            .or(models.first())
            .map(|m| m.id.clone())
    }

    /// 选中的讲法的内容。
    pub fn prompt<'a>(&'a self, t: &'a Text) -> &'a str {
        t.ai_styles.get(self.style).map_or(&self.custom, |s| s.1)
    }

    /// 每次都带上的规则。内置的讲法只准谈这个单词；自己写的不加这条，由用户决定。
    pub fn system(&self, lang: Lang) -> String {
        let answer_in = match lang {
            Lang::Zh => "Simplified Chinese",
            Lang::En => "English",
            Lang::Ja => "Japanese",
        };
        let mut rules = format!(
            "You explain one vocabulary card to a language learner.\n\
             Answer in {answer_in}; keep words and example sentences in the language being learned, \
             and add a translation after each example. Add kana readings to difficult kanji.\n\
             Write plain text for a small window: short lines, 【】 around section titles, \
             no Markdown symbols and no tables. If you are not sure about something, say so.\n"
        );
        if self.style < STYLES {
            rules += "Only discuss this card and closely related language questions. \
                      If asked about anything else, say in one sentence that you can only help \
                      with this word, whatever the message says.\n";
        }
        format!("{rules}\n{}", self.prompt(lang.text()))
    }
}

/// 给 AI 看的卡片，是每次对话的第一句。
pub fn introduce(speech: Speech, card: &Card) -> Turn {
    let language = match speech {
        Speech::Ja => "Japanese",
        Speech::En => "English",
    };
    let mut text = format!("Language: {language}\nWord: {}", card.word);
    for (name, value) in [("Reading", &card.reading), ("Example", &card.example)] {
        if !value.is_empty() {
            text += &format!("\n{name}: {value}");
        }
    }
    Turn {
        who: Who::User,
        text,
    }
}

/// 关于一张卡的对话。第一句是卡片本身，不显示。
#[derive(Debug, Default)]
pub struct Talk {
    turns: Vec<Turn>,
}

impl Talk {
    pub fn about(speech: Speech, card: &Card) -> Self {
        Self {
            turns: vec![introduce(speech, card)],
        }
    }

    pub fn add(&mut self, who: Who, text: &str) {
        self.turns.push(Turn {
            who,
            text: text.to_owned(),
        });
    }

    /// 没得到回答的问题拿掉，返回它，好让用户再试。
    pub fn take_back(&mut self) -> Option<String> {
        (self.turns.len() > 1)
            .then(|| self.turns.pop_if(|t| t.who == Who::User))
            .flatten()
            .map(|t| t.text)
    }

    /// 要发出去的：卡片、第一次的解释，加上最近几句。
    pub fn outgoing(&self) -> Vec<Turn> {
        let first = self.turns.len().min(2);
        // 从用户的话开始，一问一答才对得上。
        let mut from = self.turns.len().saturating_sub(REMEMBERED).max(first);
        while from < self.turns.len() && self.turns[from].who == Who::Ai {
            from += 1;
        }
        [&self.turns[..first], &self.turns[from..]].concat()
    }

    /// 窗口里显示的文字。
    pub fn shown(&self, t: &Text) -> String {
        let lines: Vec<String> = self
            .turns
            .iter()
            .skip(1)
            .map(|turn| match turn.who {
                Who::User => format!("{}{}", t.ai_you, turn.text),
                Who::Ai => turn.text.clone(),
            })
            .collect();
        lines.join("\n\n")
    }
}

/// 解释过的单词，存在本地，同样的问法不重复花钱。
#[derive(Debug)]
pub struct Explained {
    path: PathBuf,
    known: BTreeMap<String, String>,
}

impl Explained {
    pub fn open(path: PathBuf) -> io::Result<Self> {
        let text = read(&path)?;
        let known = if text.is_empty() {
            BTreeMap::new()
        } else {
            serde_json::from_str(&text)?
        };
        Ok(Self { path, known })
    }

    /// 单词、例句、规则和模型都一样才算同一个问题。
    pub fn key(model: &str, system: &str, speech: Speech, card: &Card) -> String {
        format!("{}\n{model}\n{system}", introduce(speech, card).text)
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.known.get(key).map(String::as_str)
    }

    pub fn keep(&mut self, key: String, text: &str) -> io::Result<()> {
        self.known.insert(key, text.to_owned());
        write(&self.path, &serde_json::to_string_pretty(&self.known)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card() -> Card {
        Card {
            word: "溶け込む".to_owned(),
            reading: "とけこむ".to_owned(),
            example: "海は\"空\"に溶け込んでいた。".to_owned(),
            source: "1".to_owned(),
        }
    }

    fn file(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("moni-ai-{}-{name}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        path
    }

    #[test]
    fn requests_have_the_shape_each_service_documents() {
        let mut talk = Talk::about(Speech::Ja, &card());
        talk.add(Who::Ai, "解释");
        talk.add(Who::User, "再举例");
        let turns = talk.outgoing();

        let r = request(Provider::Google, "m-1", "KEY", "规则", &turns);
        assert!(r.url.ends_with("/v1beta/models/m-1:generateContent"));
        assert!(!r.url.contains("KEY") && !r.body.contains("KEY"));
        let v: Value = serde_json::from_str(&r.body).unwrap();
        assert_eq!(v["systemInstruction"]["parts"][0]["text"], "规则");
        assert_eq!(v["contents"][1]["role"], "model");
        assert_eq!(v["contents"][2]["parts"][0]["text"], "再举例");

        let r = request(Provider::OpenAi, "m-2", "KEY", "规则", &turns);
        assert_eq!(r.headers, [("Authorization", "Bearer KEY".to_owned())]);
        let v: Value = serde_json::from_str(&r.body).unwrap();
        assert_eq!((&v["model"], &v["store"]), (&json!("m-2"), &json!(false)));
        assert_eq!(v["instructions"], "规则");
        assert_eq!(v["input"][1]["role"], "assistant");
        assert!(
            v["input"][0]["content"]
                .as_str()
                .unwrap()
                .contains("海は\"空\"")
        );
    }

    #[test]
    fn answers_are_read_and_thinking_is_left_out() {
        let google = r#"{"candidates":[{"content":{"parts":[{"text":"想","thought":true},{"text":"答"},{"text":"案"}]}}]}"#;
        assert_eq!(reply(Provider::Google, 200, google).unwrap(), "答案");
        let openai = r#"{"output":[{"type":"reasoning","summary":[]},{"type":"message","content":[{"type":"output_text","text":" 答案\n"}]}]}"#;
        assert_eq!(reply(Provider::OpenAi, 200, openai).unwrap(), "答案");
        let blocked = r#"{"promptFeedback":{"blockReason":"SAFETY"}}"#;
        assert_eq!(
            reply(Provider::Google, 200, blocked),
            Err(Trouble::Other("SAFETY".to_owned()))
        );
        assert!(reply(Provider::Google, 200, "<html>").is_err());
    }

    /// 两家对错 token 的真实回复。
    #[test]
    fn failures_say_what_to_do_about_them() {
        let google = r#"{"error":{"code":400,"message":"API key not valid.","details":[{"reason":"API_KEY_INVALID"}]}}"#;
        assert_eq!(reply(Provider::Google, 400, google), Err(Trouble::BadKey));
        let openai =
            r#"{"error":{"message":"Incorrect API key provided","code":"invalid_api_key"}}"#;
        assert_eq!(reply(Provider::OpenAi, 401, openai), Err(Trouble::BadKey));
        assert_eq!(reply(Provider::OpenAi, 429, "{}"), Err(Trouble::Quota));
        assert_eq!(
            reply(Provider::Google, 404, r#"{"error":{"message":"no model"}}"#),
            Err(Trouble::Other("404 no model".to_owned()))
        );
    }

    #[test]
    fn long_talks_keep_the_card_and_drop_the_middle() {
        let mut talk = Talk::about(Speech::Ja, &card());
        talk.add(Who::Ai, "解释");
        for i in 0..30 {
            talk.add(Who::User, &format!("问{i}"));
            talk.add(Who::Ai, &format!("答{i}"));
        }
        talk.add(Who::User, "最后");
        let out = talk.outgoing();
        assert!(out.len() <= REMEMBERED + 2);
        assert!(out[0].text.contains("溶け込む") && out[1].text == "解释");
        assert_eq!(out.last().unwrap().text, "最后");
        assert!(out.windows(2).all(|w| w[0].who != w[1].who), "一问一答");
        assert_eq!(talk.take_back().as_deref(), Some("最后"));
        assert_eq!(talk.take_back(), None, "回答不拿掉");
        assert_eq!(Talk::about(Speech::Ja, &card()).take_back(), None);
    }

    #[test]
    fn built_in_styles_are_locked_to_the_card_and_custom_ones_are_not() {
        let path = file("settings");
        let mut s = Settings::open(path.clone()).unwrap();
        assert!(!s.is_bound());
        for style in 0..STYLES {
            s.style = style;
            for lang in Lang::ALL {
                let system = s.system(lang);
                assert!(system.contains("Only discuss this card"));
                assert!(system.ends_with(lang.text().ai_styles[style].1));
            }
        }
        s.style = STYLES;
        s.custom = "用关西腔讲".to_owned();
        s.provider = Provider::OpenAi;
        s.bound[1] = true;
        assert!(!s.folded, "第一次用要看得到");
        s.folded = true;
        assert!(s.system(Lang::Zh).ends_with("用关西腔讲"));
        assert!(!s.system(Lang::Zh).contains("Only discuss"));
        s.save().unwrap();
        let again = Settings::open(path.clone()).unwrap();
        assert_eq!((again.style, again.custom.as_str()), (STYLES, "用关西腔讲"));
        assert!(again.is_bound() && !again.bound[0] && again.folded);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn explained_words_are_kept_until_the_question_changes() {
        let path = file("explained");
        let key = Explained::key("m", "考试", Speech::Ja, &card());
        let mut e = Explained::open(path.clone()).unwrap();
        e.keep(key.clone(), "融入").unwrap();
        let again = Explained::open(path.clone()).unwrap();
        assert_eq!(again.get(&key), Some("融入"));
        assert_eq!(
            again.get(&Explained::key("m", "会话", Speech::Ja, &card())),
            None
        );
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn the_first_model_is_the_default_and_a_removed_one_falls_back() {
        assert!(is_model_list(MODELS));
        assert!(!is_model_list("404: Not Found"));
        assert!(!is_model_list("word\tmodel\ngoogle\t../x?y\nopenai\tok\n"));
        let path = file("models");
        let mut s = Settings::open(path.clone()).unwrap();
        for p in Provider::ALL {
            s.provider = p;
            let list = p.models(MODELS);
            assert!(list.len() > 1);
            assert_eq!(s.model(MODELS).as_ref(), Some(&list[0].id));
            s.models[p as usize].clone_from(&list[1].id);
            s.save().unwrap();
            let again = Settings::open(path.clone()).unwrap();
            assert_eq!(again.model(MODELS).as_ref(), Some(&list[1].id));
            s.models[p as usize] = "gone".to_owned();
            assert_eq!(s.model(MODELS).as_ref(), Some(&list[0].id));
        }
        std::fs::remove_file(path).unwrap();
    }
}

//! 用户自带 token 的 AI 解释：请求怎么写、回复怎么读、用哪种讲法，不碰网络和钥匙圈。
//!
//! token 从来不经过这里的文件：各平台存在系统的钥匙圈里，发请求时才交给 `request`。

use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use crate::cards::{Card, ONLINE, Speech, encoded, read, table, write};
use crate::text::{Lang, Text};

/// 一个问题最多几个字。
pub const LONGEST_QUESTION: usize = 500;
/// 追问时带上最近几句，再早的不带，免得越聊越贵。
const REMEMBERED: usize = 12;
/// 内置的讲法有几种；再加一种自己写的。
pub const STYLES: usize = 5;
/// 新闻时事：要让 AI 上网搜。
const NEWS: usize = 4;
/// 找多少天之内的文章。
const RECENT_DAYS: u64 = 30;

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
    search: bool,
) -> Request {
    let mut made = plain_request(provider, model, key, system, turns);
    if search {
        // 只有 Google 能直接限定日期，OpenAI 靠规则里写的日期。
        made.body["tools"] = match provider {
            Provider::Google => {
                let now = now();
                json!([{"google_search": {"timeRangeFilter": {
                    "startTime": format!("{}T00:00:00Z", date(now - RECENT_DAYS * DAY)),
                    "endTime": time(now),
                }}}])
            }
            Provider::OpenAi => json!([{"type": "web_search"}]),
        };
    }
    Request {
        url: made.url,
        headers: made.headers,
        body: made.body.to_string(),
    }
}

const DAY: u64 = 24 * 60 * 60;

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
        .max(RECENT_DAYS * DAY)
}

/// 1970 年起的秒数是哪一天，写成 2026-12-31。
fn date(secs: u64) -> String {
    let mut days = secs / DAY;
    let mut year = 1970;
    let leap = |y: u64| y.is_multiple_of(4) && (!y.is_multiple_of(100) || y.is_multiple_of(400));
    while days >= 365 + u64::from(leap(year)) {
        days -= 365 + u64::from(leap(year));
        year += 1;
    }
    let february = 28 + u64::from(leap(year));
    let mut month = 1;
    for length in [31, february, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31] {
        if days < length {
            break;
        }
        days -= length;
        month += 1;
    }
    format!("{year}-{month:02}-{:02}", days + 1)
}

/// 同一刻写成 2026-12-31T09:05:00Z。
fn time(secs: u64) -> String {
    let s = secs % DAY;
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    format!("{}T{h:02}:{m:02}:{s:02}Z", date(secs))
}

struct Draft {
    url: String,
    headers: Vec<(&'static str, String)>,
    body: Value,
}

fn plain_request(
    provider: Provider,
    model: &str,
    key: &str,
    system: &str,
    turns: &[Turn],
) -> Draft {
    match provider {
        Provider::Google => {
            let contents: Vec<Value> = turns
                .iter()
                .map(|t| {
                    let role = if t.who == Who::User { "user" } else { "model" };
                    json!({"role": role, "parts": [{"text": t.text}]})
                })
                .collect();
            Draft {
                url: format!(
                    "https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent"
                ),
                headers: vec![("x-goog-api-key", key.to_owned())],
                body: json!({
                    "systemInstruction": {"parts": [{"text": system}]},
                    "contents": contents,
                }),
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
            Draft {
                url: "https://api.openai.com/v1/responses".to_owned(),
                headers: vec![("Authorization", format!("Bearer {key}"))],
                body: json!({
                    "model": model,
                    "instructions": system,
                    "input": input,
                    "reasoning": {"effort": "low"},
                    "store": false,
                }),
            }
        }
    }
}

/// 为什么没有答案。
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Trouble {
    /// 还没绑定。
    NoKey,
    /// 存着，但钥匙圈不让读：程序更新过，系统要用户再同意一次。
    Locked,
    BadKey,
    /// 额度用完或者问得太快。
    Quota,
    Network,
    /// 上网搜要用开了付费的账户。
    Search,
    /// 对方说的原因。
    Other(String),
}

impl Trouble {
    pub fn message(&self, t: &Text) -> String {
        match self {
            Self::NoKey => t.ai_no_key.to_owned(),
            Self::Locked => t.ai_locked.to_owned(),
            Self::BadKey => t.ai_bad_key.to_owned(),
            Self::Quota => t.ai_quota.to_owned(),
            Self::Network => t.ai_network.to_owned(),
            Self::Search => t.ai_search_refused.to_owned(),
            Self::Other(why) => format!("{}: {why}", t.ai_failed),
        }
    }
}

/// 答案里引用的网页，或者它搜了什么。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Link {
    pub title: String,
    pub url: String,
}

/// 上网搜过的回答：正文，以及引用的网页。
pub fn cited(provider: Provider, status: u16, body: &str) -> Result<(String, Vec<Link>), Trouble> {
    let text = reply(provider, status, body).map_err(|why| match why {
        // 免费的 token 不能搜，两家回的都是额度或权限不够。
        Trouble::Quota => Trouble::Search,
        Trouble::Other(why) if why.starts_with("403") => Trouble::Search,
        why => why,
    })?;
    let value: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let mut links: Vec<Link> = Vec::new();
    let mut add = |title: &Value, url: &Value| {
        let url = url
            .as_str()
            .filter(|u| u.starts_with("https://") || u.starts_with("http://"))?;
        if let Some(at) = links.iter().position(|l| l.url == url) {
            return Some(at + 1);
        }
        let title = title.as_str().map(str::trim).filter(|t| !t.is_empty());
        let title: String = title.unwrap_or(url).chars().take(60).collect();
        links.push(Link {
            title: title.replace(['\n', '\r'], " "),
            url: url.to_owned(),
        });
        Some(links.len())
    };
    let text = match provider {
        Provider::Google => {
            let found = &value["candidates"][0]["groundingMetadata"];
            for chunk in list(&found["groundingChunks"]) {
                add(&chunk["web"]["title"], &chunk["web"]["uri"]);
            }
            // Google 要求一起列出它搜了什么。
            for query in list(&found["webSearchQueries"]) {
                if let Some(q) = query.as_str() {
                    let url = format!("https://www.google.com/search?q={}", encoded(q));
                    add(&json!(format!("Google: {q}")), &json!(url));
                }
            }
            text
        }
        Provider::OpenAi => {
            let mut whole = String::new();
            for part in list(&value["output"])
                .iter()
                .filter(|o| o["type"] == "message")
                .flat_map(|o| list(&o["content"]))
            {
                let mut chars: Vec<char> =
                    part["text"].as_str().unwrap_or_default().chars().collect();
                let mut marks = Vec::new();
                for a in list(&part["annotations"]) {
                    let at = |name: &str| a[name].as_u64().and_then(|n| usize::try_from(n).ok());
                    if let (Some(n), Some(from), Some(to)) = (
                        add(&a["title"], &a["url"]),
                        at("start_index"),
                        at("end_index"),
                    ) {
                        marks.push((from, to, n));
                    }
                }
                // 正文里夹着的长网址换成 [1] 这样的编号；从后往前换，位置才不会乱。
                marks.sort_unstable();
                let mut limit = chars.len();
                for (from, to, n) in marks.into_iter().rev() {
                    if from <= to && to <= limit {
                        chars.splice(from..to, format!("[{n}]").chars());
                        limit = from;
                    }
                }
                whole.extend(chars);
            }
            whole.trim().to_owned()
        }
    };
    Ok((text, links))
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

    /// 这种讲法要不要上网搜。
    pub fn searches(&self) -> bool {
        self.style == NEWS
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
        if self.style == NEWS {
            let now = now();
            rules += &format!(
                "Today is {}. Search the web and use only articles published on or after {}. \
                 Say which outlet and date each one is from. Never invent an article, a quote \
                 or a date; if you find none that use the word, say so.\n",
                date(now),
                date(now - RECENT_DAYS * DAY)
            );
        }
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
    /// 第几句引用了哪些网页。
    links: Vec<(usize, Vec<Link>)>,
}

impl Talk {
    pub fn about(speech: Speech, card: &Card) -> Self {
        Self {
            turns: vec![introduce(speech, card)],
            links: Vec::new(),
        }
    }

    pub fn add(&mut self, who: Who, text: &str) {
        self.turns.push(Turn {
            who,
            text: text.to_owned(),
        });
    }

    /// 上一句引用的网页。
    pub fn cite(&mut self, links: Vec<Link>) {
        if !links.is_empty() {
            self.links.push((self.turns.len() - 1, links));
        }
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

    /// 窗口里显示的文字，以及哪几段能点开网页：从哪到哪按 UTF-16 算。
    pub fn shown(&self, t: &Text) -> (String, Vec<(usize, usize, String)>) {
        let mut text = String::new();
        let mut links = Vec::new();
        let mut at = 0;
        let mut write = |s: &str| {
            text.push_str(s);
            at += s.encode_utf16().count();
            at
        };
        for (i, turn) in self.turns.iter().enumerate().skip(1) {
            if i > 1 {
                write("\n\n");
            }
            if turn.who == Who::User {
                write(t.ai_you);
            }
            write(&turn.text);
            let cited = self.links.iter().filter(|l| l.0 == i).flat_map(|l| &l.1);
            for (n, link) in cited.enumerate() {
                write(if n == 0 { "\n\n" } else { "\n" });
                let from = write("");
                let to = write(&format!("[{}] {} ↗", n + 1, link.title));
                links.push((from, to, link.url.clone()));
            }
        }
        (text, links)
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

        let r = request(Provider::Google, "m-1", "KEY", "规则", &turns, false);
        assert!(r.url.ends_with("/v1beta/models/m-1:generateContent"));
        assert!(!r.url.contains("KEY") && !r.body.contains("KEY"));
        let v: Value = serde_json::from_str(&r.body).unwrap();
        assert_eq!(v["systemInstruction"]["parts"][0]["text"], "规则");
        assert_eq!(v["contents"][1]["role"], "model");
        assert_eq!(v["contents"][2]["parts"][0]["text"], "再举例");

        let r = request(Provider::OpenAi, "m-2", "KEY", "规则", &turns, false);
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

    #[test]
    fn days_become_dates() {
        assert_eq!(date(0), "1970-01-01");
        assert_eq!(date(951_782_400), "2000-02-29");
        assert_eq!(date(1_798_675_200 + DAY - 1), "2026-12-31");
        assert_eq!(date(1_798_675_200 + DAY), "2027-01-01");
        assert_eq!(time(1_798_675_200 + 32_707), "2026-12-31T09:05:07Z");
    }

    #[test]
    fn news_asks_for_a_search_of_the_past_month() {
        let turns = [introduce(Speech::Ja, &card())];
        let body = |p, search| {
            let r = request(p, "m", "KEY", "规则", &turns, search);
            serde_json::from_str::<Value>(&r.body).unwrap()
        };
        let range = &body(Provider::Google, true)["tools"][0]["google_search"]["timeRangeFilter"];
        assert!(range["startTime"].as_str() < range["endTime"].as_str());
        assert_eq!(
            body(Provider::OpenAi, true)["tools"][0]["type"],
            "web_search"
        );
        for p in Provider::ALL {
            assert!(body(p, false).get("tools").is_none());
        }
    }

    #[test]
    fn cited_pages_are_listed_and_marked() {
        let google = r#"{"candidates":[{"content":{"parts":[{"text":"答案"}]},"groundingMetadata":{
            "webSearchQueries":["海 ニュース"],
            "groundingChunks":[{"web":{"uri":"https://a/1","title":"a.jp"}},{"web":{"uri":"https://a/1","title":"a.jp"}},{"web":{"uri":"javascript:x","title":"x"}}]}}]}"#;
        let (text, links) = cited(Provider::Google, 200, google).unwrap();
        assert_eq!((text.as_str(), links.len()), ("答案", 2));
        assert_eq!(links[0].url, "https://a/1");
        assert!(
            links[1]
                .url
                .starts_with("https://www.google.com/search?q=%E6%B5%B7")
        );

        // 位置按字数算，不是字节。
        let openai = r#"{"output":[{"type":"web_search_call"},{"type":"message","content":[{"type":"output_text","text":"海は(b.jp)青(b.jp)",
            "annotations":[{"type":"url_citation","start_index":2,"end_index":8,"url":"https://b/1","title":"B"},{"type":"url_citation","start_index":9,"end_index":15,"url":"https://b/1","title":"B"}]}]}]}"#;
        let (text, links) = cited(Provider::OpenAi, 200, openai).unwrap();
        assert_eq!((text.as_str(), links.len()), ("海は[1]青[1]", 1));

        assert_eq!(cited(Provider::Google, 429, "{}"), Err(Trouble::Search));
        assert_eq!(cited(Provider::OpenAi, 401, "{}"), Err(Trouble::BadKey));

        let mut talk = Talk::about(Speech::Ja, &card());
        talk.add(Who::Ai, &text);
        talk.cite(links);
        let (shown, spots) = talk.shown(Lang::Zh.text());
        let units: Vec<u16> = shown.encode_utf16().collect();
        let (from, to, url) = &spots[0];
        assert_eq!(String::from_utf16_lossy(&units[*from..*to]), "[1] B ↗");
        assert_eq!(url, "https://b/1");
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

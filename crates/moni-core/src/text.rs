//! 界面文字：中文、英文、日文各一份，两个平台共用。
//!
//! 启动时按系统的首选语言列表自动匹配，不在支持范围内时回退为英文；
//! 可在菜单里随时切换，也可以用 `--lang zh|en|ja` 指定初始语言。
//! 出错时附带的技术细节和自检报告不翻译，那是给开发者看的。

use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Lang {
    Zh = 0,
    En = 1,
    Ja = 2,
}

#[derive(Debug, Eq, PartialEq)]
pub struct Text {
    /// 应用名称（窗口标题等）。
    pub app_name: &'static str,
    /// 图标加载失败时菜单栏显示的短名称。
    pub short_name: &'static str,
    /// 托盘或菜单栏图标的提示。
    pub tip: &'static str,

    pub follow_mode: &'static str,
    pub stay: &'static str,
    pub chase: &'static str,
    pub ctrl_hint: &'static str,
    /// 换角色，以及各角色的名字。
    pub skin: &'static str,
    pub cat: &'static str,
    pub frog: &'static str,
    pub rabbit: &'static str,
    pub plush: &'static str,
    pub size: &'static str,
    pub speed: &'static str,
    /// 慢、中、快。
    pub speeds: [&'static str; 3],
    pub play: &'static str,
    pub mood: &'static str,
    pub on: &'static str,
    pub off: &'static str,
    pub language: &'static str,
    /// 单词卡：抽一张、单词本，以及各词库的名字。
    pub draw_card: &'static str,
    pub word_book: &'static str,
    /// 多久来一个新单词，顺序同 `Pace::ALL`；多久复习一个，没有第一项。
    pub pace: &'static str,
    pub review: &'static str,
    pub paces: [&'static str; 6],
    pub decks: &'static str,
    pub deck_names: [&'static str; 7],
    /// 卡片标题的开头：这张是新单词还是复习。
    pub new_word: &'static str,
    pub old_word: &'static str,
    /// 卡片上的按钮；后两个只在单词本里出现。
    pub card_skip: &'static str,
    pub card_keep: &'static str,
    pub card_speak: &'static str,
    pub card_stop: &'static str,
    pub card_remove: &'static str,
    pub card_next: &'static str,
    /// 单词下面那行小字：词库里和单词本里。
    pub swipe_hint: &'static str,
    pub swipe_next: &'static str,
    /// 跳出来复习的那张：滑走就收起来，以及滑的时候盖上的字。
    pub swipe_done: &'static str,
    pub card_done: &'static str,
    /// 卡片上的提示。
    pub deck_done: &'static str,
    pub book_empty: &'static str,
    pub no_example: &'static str,
    /// 圈选文字放进单词本：按钮和结果。
    pub pick_word: &'static str,
    /// 圈了字时播放按钮的名字。
    pub play_selected: &'static str,
    pub pick_nothing: &'static str,
    pub picked: &'static str,
    pub picked_already: &'static str,
    /// 自动播放的按钮（关着、开着）、真人录音的出处、去系统设置下载声音。
    pub auto_off: &'static str,
    /// 播放次数按钮的提示。
    pub play_times: &'static str,
    pub auto_on: &'static str,
    pub recorded: &'static str,
    pub better_voice: &'static str,
    pub pick_long: &'static str,
    pub no_voice: &'static str,
    pub book_failed: &'static str,
    /// 检查更新：菜单里的一项，以及提醒窗口。
    pub update_check: &'static str,
    pub update_checking: &'static str,
    pub update_found: &'static str,
    pub update_now: &'static str,
    pub update_how: &'static str,
    pub update_newest: &'static str,
    pub update_own: &'static str,
    pub update_failed: &'static str,
    pub update_get: &'static str,
    pub update_later: &'static str,
    /// 单词卡的 AI 解释：设置窗口、卡片下面的对话和各种提示。
    pub ai_settings: &'static str,
    pub ai_explain: &'static str,
    /// 还没绑定时接在按钮的字后面。
    pub ai_bind_first: &'static str,
    /// 卡片最下面那一栏的标题和说明。
    pub ai_mode: &'static str,
    pub ai_mode_hint: &'static str,
    pub ai_custom: &'static str,
    pub ai_ask: &'static str,
    pub ai_hint: &'static str,
    pub ai_you: &'static str,
    pub ai_thinking: &'static str,
    pub ai_no_key: &'static str,
    /// 存着，但系统不让读。
    pub ai_locked: &'static str,
    pub ai_bad_key: &'static str,
    pub ai_quota: &'static str,
    pub ai_network: &'static str,
    pub ai_search_refused: &'static str,
    pub ai_search_note: &'static str,
    pub ai_failed: &'static str,
    pub ai_long: &'static str,
    pub ai_steps: &'static str,
    pub ai_open_page: &'static str,
    pub ai_test: &'static str,
    pub ai_testing: &'static str,
    pub ai_bound: &'static str,
    pub ai_unbound: &'static str,
    pub ai_forget: &'static str,
    pub ai_style: &'static str,
    /// 接在预设的模型名后面。
    pub ai_default: &'static str,
    pub ai_custom_hint: &'static str,
    pub ai_privacy_google: &'static str,
    pub ai_privacy_openai: &'static str,
    /// 内置的讲法：名字和内容。
    pub ai_styles: [(&'static str, &'static str); crate::ai::STYLES],
    pub show_all: &'static str,
    pub trick: &'static str,
    pub scoot: &'static str,
    pub reset: &'static str,
    pub exit: &'static str,

    pub usage: &'static str,
    pub failed: &'static str,
    pub already_running: &'static str,
    pub mouse_off: &'static str,
    pub window_failed: &'static str,
    pub cat_failed: &'static str,
    pub smear_failed: &'static str,
    pub icon_failed: &'static str,
    /// 动物园。
    pub zoo: crate::zoo::words::Words,
}

static ZH: Text = Text {
    app_name: "墨霓",
    short_name: "墨",
    tip: "墨霓（右键/左键打开菜单）",
    follow_mode: "跟随模式",
    stay: "自由放置",
    chase: "鼠标跟随奔跑",
    ctrl_hint: "跟随时按住 Ctrl 才能点和拖",
    skin: "角色",
    cat: "小猫",
    frog: "青蛙",
    rabbit: "班傑明",
    plush: "测试蛙",
    size: "大小",
    speed: "奔跑速度",
    speeds: ["慢", "中", "快"],
    play: "鼠标互动",
    mood: "随电脑状态变表情",
    on: "开",
    off: "关",
    language: "语言",
    draw_card: "抽一张单词卡",
    word_book: "单词本",
    pace: "学新单词",
    review: "复习单词本",
    paces: [
        "集中学习",
        "每五分钟",
        "每十分钟",
        "每三十分钟",
        "每小时",
        "关闭",
    ],
    decks: "词库",
    deck_names: [
        "日语 N3",
        "日语 N2",
        "日语 N1",
        "英语 高中",
        "英语 四六级",
        "英语 托福雅思",
        "英语 GRE",
    ],
    new_word: "新单词",
    old_word: "复习",
    card_skip: "不要",
    card_keep: "保存",
    card_speak: "播放",
    card_stop: "停止",
    card_remove: "移出",
    card_next: "下一张",
    swipe_hint: "左右滑",
    swipe_next: "← 左右滑换下一张 →",
    swipe_done: "← 复习好了就左右滑 →",
    card_done: "复习好了",
    deck_done: "这个词库刷完了，换一个吧",
    book_empty: "单词本还是空的，先去抽几张吧",
    no_example: "（还没有例句）",
    pick_word: "加入单词本",
    play_selected: "播放圈选",
    pick_nothing: "先在卡片或解释里圈选一个日语或英语单词",
    picked: "已加入单词本：",
    picked_already: "已经在单词本里：",
    auto_off: "⟳ 自动播放",
    play_times: "按一次播放念几遍",
    auto_on: "自动",
    recorded: "真人录音：Wikimedia Commons",
    better_voice: "下载更自然的声音…",
    pick_long: "太长了，一次加一个单词",
    no_voice: "没有这个语言的声音，请在系统设置里下载",
    book_failed: "没能存下来",
    update_check: "检查更新",
    update_checking: "正在检查…",
    update_found: "有新版本",
    update_now: "你现在用的是",
    update_how: "下载后解压，退出旧的，再换成新的就好。单词本和设置都会留着。",
    update_newest: "已经是最新版本",
    update_own: "这份是自己编译的，没有版本号。最新发布的是",
    update_failed: "没查到，可能连不上 GitHub，等一下再试",
    update_get: "去下载",
    update_later: "以后再说",
    ai_settings: "AI 设置",
    ai_explain: "AI 讲解这个单词",
    ai_bind_first: "（先绑定 token）",
    ai_mode: "AI 讲解方式",
    ai_mode_hint: "选一种让 AI 照着讲，设定一次就好",
    ai_custom: "自己编辑",
    ai_ask: "发送",
    ai_hint: "继续问这个单词…",
    ai_you: "你：",
    ai_thinking: "正在想…",
    ai_no_key: "还没绑定 token，请先到「AI 设置」绑定",
    ai_locked: "token 还在，但系统没让读。重试并点「始终允许」，或重贴一次",
    ai_bad_key: "token 不对，请重新复制一次",
    ai_quota: "额度用完了，或者问得太快，等一下再试",
    ai_network: "连不上，请检查网络",
    ai_search_refused: "这个 token 不能上网搜新闻。Google 要在账户里开通付费（每月前 5000 次搜索免费），OpenAI 要有余额；也可能是问得太快",
    ai_search_note: "会上网搜最近一个月的新闻，token 要开通付费才能用",
    ai_failed: "没有成功",
    ai_long: "太长了，请短一点",
    ai_steps: "1. 打开申请页面，登录后建立一个 API key\n2. 复制 key，贴到下面\n3. 点「测试并保存」",
    ai_open_page: "打开申请页面",
    ai_test: "测试并保存",
    ai_testing: "正在测试…",
    ai_bound: "已绑定，不用再贴。token 由系统加密保存在这台电脑",
    ai_unbound: "还没绑定",
    ai_forget: "删除 token",
    ai_style: "讲解方式",
    ai_default: "（预设，最省）",
    ai_custom_hint: "写下你想要的讲法，例如：用简单的日语解释，再给三个工作上会用到的例句。",
    ai_privacy_google: "只有你点了 AI 才会发送单词、例句和你的问题。Google 免费额度的内容会用来改进产品，也可能有人工查看，请不要输入隐私或公司机密。",
    ai_privacy_openai: "只有你点了 AI 才会发送单词、例句和你的问题。费用由你的 OpenAI 账户支付，请先确认账户有额度。",
    ai_styles: [
        (
            "考试模式",
            "为准备考试的人讲解（日语以 JLPT、英语以四六级、托福、雅思为准）。依次写：【意思】词性和最常考的意思；【考点】接续、搭配或介词；【易混】两三个容易选错的词和分辨方法；【例句】两句；【小测】一道仿真四选一，答案和理由放在最后。总共不超过 300 字。",
        ),
        (
            "讲故事",
            "用这个单词讲一个小故事，帮人记住它。依次写：【故事】用正在学的语言写六到八句短句，情节简单有趣、有开头和结尾，用词比这个单词简单；每句单独一行，下一行写翻译。这个单词至少自然地出现三次，可以变形，每次都用「」括起来。【意思】一句话说明它在故事里的意思。【记住它】一句话把故事的画面和这个单词连起来。总共不超过 350 字。用户说“再来一个”时换一个完全不同的故事。",
        ),
        (
            "对话",
            "用这个单词写一段真实的对话。依次写：【场景】一句话说明谁在哪里、是什么关系；【对话】A 和 B 来回八句，用正在学的语言写口语，每句单独一行，下一行写翻译；这个单词至少自然地出现两次，可以变形，每次都用「」括起来。【语气】一句话说明它对谁能说、口语还是书面。【轮到你】最后由 A 问用户一句，请用户用这个单词回答。用户回答后，先用一两句指出可以改进的地方，再接着扮演 A 往下聊，每次只说一两句。第一次总共不超过 350 字。",
        ),
        (
            "发音详解",
            "为想听懂、说得自然的人讲发音。依次写：【单词】音标或假名、重音或音调，以及容易念错的地方，音调不确定就说不确定；【例句】三句日常会说的短句，每句占四行：原句单独一行；“慢读：”逐词标音；“实际：”连起来说时的音，用 ‿ 标出连读；“变化：”指出哪里连读、弱化、省略或同化，以及为什么。英语注意弱读、连读、闪音和吞音；日语注意音便、促音、长音、元音无声化、ん 的变化和口语缩略。【跟读】一句练习的话和停顿的位置。英语用 IPA，日语用假名。总共不超过 400 字。",
        ),
        (
            "新闻时事",
            "上网找最近一个月里有用到这个单词的新闻，拿来讲这个单词。挑两到三篇，每篇依次写：【新闻】媒体、日期和标题；【讲了什么】一句话；【怎么用】用正在学的语言写一句你自己的例句，照那篇的用法，把这个单词用「」括起来，下一行写翻译；【学到什么】它在这里的意思、搭配或语气。原文只引用标题或很短的一小段，不要大段照抄。最后写【小结】一句话说明新闻里最常怎么用它。找不到就直说，可以改找它的常见变形。总共不超过 350 字。",
        ),
    ],
    show_all: "演一遍表情",
    trick: "表演才艺",
    scoot: "蹭屁股",
    reset: "重置到右下角任务栏",
    exit: "退出精灵",
    usage: "用法",
    failed: "出错",
    already_running: "已经有一只在跑了",
    mouse_off: "鼠标互动不可用",
    window_failed: "画面提交失败",
    cat_failed: "猫没画出来",
    smear_failed: "印子没画出来",
    icon_failed: "菜单栏图标没画出来",
    zoo: crate::zoo::words::ZH,
};

static EN: Text = Text {
    app_name: "Moni",
    short_name: "M",
    tip: "Moni (Click to open menu)",
    follow_mode: "Follow Mode",
    stay: "Free Placement",
    chase: "Follow Cursor",
    ctrl_hint: "Hold Ctrl to click or drag while following",
    skin: "Character",
    cat: "Cat",
    frog: "Frog",
    rabbit: "Benjamin",
    plush: "Test Frog",
    size: "Size",
    speed: "Run Speed",
    speeds: ["Slow", "Medium", "Fast"],
    play: "Mouse Interactions",
    mood: "React to System Status",
    on: "On",
    off: "Off",
    language: "Language",
    draw_card: "Draw a Word Card",
    word_book: "Word Book",
    pace: "Learn New Words",
    review: "Review Word Book",
    paces: [
        "Focus",
        "Every 5 Minutes",
        "Every 10 Minutes",
        "Every 30 Minutes",
        "Every Hour",
        "Off",
    ],
    decks: "Word Deck",
    deck_names: [
        "Japanese N3",
        "Japanese N2",
        "Japanese N1",
        "English: Basic",
        "English: Intermediate",
        "English: TOEFL / IELTS",
        "English: GRE",
    ],
    new_word: "New",
    old_word: "Review",
    card_skip: "Skip",
    card_keep: "Save",
    card_speak: "Play",
    card_stop: "Stop",
    card_remove: "Remove",
    card_next: "Next",
    swipe_hint: "Swipe",
    swipe_next: "← Swipe for next →",
    swipe_done: "← Swipe when done →",
    card_done: "Done",
    deck_done: "You finished this deck. Try another one!",
    book_empty: "Your word book is empty. Draw some cards first!",
    no_example: "(No example yet)",
    pick_word: "Add to Word Book",
    play_selected: "Selection",
    pick_nothing: "Select a Japanese or English word on the card first",
    picked: "Added: ",
    picked_already: "Already saved: ",
    auto_off: "⟳ Auto Play",
    play_times: "How many times Play reads it",
    auto_on: "Auto",
    recorded: "Recording: Wikimedia Commons",
    better_voice: "Get More Natural Voices…",
    pick_long: "Too long. One word at a time, please",
    no_voice: "No voice for this language. Add one in System Settings",
    book_failed: "Could not save",
    update_check: "Check for Updates",
    update_checking: "Checking…",
    update_found: "A new version is out:",
    update_now: "You have",
    update_how: "Download and unzip it, quit the old one, then replace it. Your word book and settings stay.",
    update_newest: "You are up to date",
    update_own: "You built this copy yourself, so it has no version number. The latest release is",
    update_failed: "Could not check. GitHub may be unreachable, so try again later",
    update_get: "Download",
    update_later: "Later",
    ai_settings: "AI Settings",
    ai_explain: "Explain with AI",
    ai_bind_first: " (add a key first)",
    ai_mode: "AI Style",
    ai_mode_hint: "How AI should explain words. Set it once",
    ai_custom: "Write My Own",
    ai_ask: "Send",
    ai_hint: "Ask more about this word…",
    ai_you: "You: ",
    ai_thinking: "Thinking…",
    ai_no_key: "No key yet. Add one in AI Settings",
    ai_locked: "Token saved, but the system blocked it. Retry and choose Always Allow, or paste it again",
    ai_bad_key: "That key was not accepted. Please copy it again",
    ai_quota: "Out of quota or too many requests. Try again later",
    ai_network: "Could not connect. Check your network",
    ai_search_refused: "This key cannot search the news. Google needs billing turned on (the first 5,000 searches each month are free) and OpenAI needs credit. You may also be asking too fast",
    ai_search_note: "Searches the past month of news. The key needs billing turned on",
    ai_failed: "That did not work",
    ai_long: "Too long. Please shorten it",
    ai_steps: "1. Open the key page, sign in and create an API key\n2. Copy the key and paste it below\n3. Choose \"Test and Save\"",
    ai_open_page: "Open Key Page",
    ai_test: "Test and Save",
    ai_testing: "Testing…",
    ai_bound: "Connected. The system keeps your key encrypted on this computer",
    ai_unbound: "Not connected yet",
    ai_forget: "Delete Key",
    ai_style: "Style",
    ai_default: " (default, cheapest)",
    ai_custom_hint: "Describe how you want words explained. For example: use simple Japanese, then give three sentences I could use at work.",
    ai_privacy_google: "The word, its example and your questions are sent only when you use AI. Google uses content from its free quota to improve its products, and people may review it. Do not enter private or confidential information.",
    ai_privacy_openai: "The word, its example and your questions are sent only when you use AI. Usage is billed to your own OpenAI account, so make sure it has credit.",
    ai_styles: [
        (
            "Exam Prep",
            "Explain for someone preparing for exams (JLPT for Japanese; TOEFL and IELTS for English). In order: 【Meaning】 part of speech and the most tested meanings; 【Test points】 grammar, collocations or prepositions; 【Easily confused】 two or three similar words and how to tell them apart; 【Examples】 two; 【Quiz】 one realistic four-choice question, with the answer and reason at the very end. At most 220 words.",
        ),
        (
            "Story",
            "Tell a short story that makes the word stick. In order: 【Story】 six to eight short sentences in the language being learned, simple and fun, with a beginning and an end, using words easier than this one; each sentence on its own line with its translation on the next. Use the word naturally at least three times, inflected if needed, in 「」 each time. 【Meaning】 one sentence on what it means in the story. 【Remember】 one sentence linking a scene to the word. At most 250 words. If the user asks for another, tell a completely different story.",
        ),
        (
            "Conversation",
            "Write a realistic conversation using the word. In order: 【Scene】 one sentence on who is talking, where, and how they know each other; 【Conversation】 eight spoken lines between A and B in the language being learned, each on its own line with its translation on the next. Use the word naturally at least twice, inflected if needed, in 「」 each time. 【Tone】 one sentence on who you can say it to and whether it is casual or formal. 【Your turn】 A asks the user one question to answer with the word. When the user answers, first point out in a sentence or two what could be better, then carry on as A, one or two sentences at a time. At most 250 words the first time.",
        ),
        (
            "Pronunciation",
            "Explain pronunciation for someone who wants to understand and sound natural. In order: 【Word】 IPA or kana, stress or pitch accent, and common mistakes, saying so when unsure of the pitch; 【Examples】 three short everyday sentences, four lines each: the sentence alone on its line; \"Slowly:\" each word transcribed; \"Naturally:\" how it sounds when joined, marking links with ‿; \"Changes:\" what is linked, weakened, dropped or assimilated, and why. For English cover weak forms, linking, flaps and dropped sounds; for Japanese cover sound changes, small っ, long vowels, devoiced vowels, ん and spoken contractions. 【Repeat】 one practice sentence with its pauses. Use IPA for English and kana for Japanese. At most 280 words.",
        ),
        (
            "In the News",
            "Search for news from the past month that uses this word, and teach the word with it. Pick two or three articles. For each, in order: 【News】 outlet, date and headline; 【About】 one sentence; 【Usage】 one sentence of your own in the language being learned that uses the word the same way, with the word in 「」 and the translation on the next line; 【Takeaway】 its meaning, collocation or tone here. Quote only headlines or a very short phrase, never long passages. End with 【Summary】 one sentence on how the news uses it most. If you find nothing, say so; you may try its common inflections. At most 250 words.",
        ),
    ],
    show_all: "Preview Expressions",
    trick: "Show a Trick",
    scoot: "Booty Scoot",
    reset: "Reset to Bottom-Right",
    exit: "Quit Moni",
    usage: "Usage",
    failed: "error",
    already_running: "Moni is already running",
    mouse_off: "Mouse interactions unavailable",
    window_failed: "Failed to update window",
    cat_failed: "Failed to render cat",
    smear_failed: "Failed to render trail",
    icon_failed: "Failed to create menu bar icon",
    zoo: crate::zoo::words::EN,
};

static JA: Text = Text {
    app_name: "モニ",
    short_name: "モ",
    tip: "モニ（クリックでメニューを開く）",
    follow_mode: "追従モード",
    stay: "自由に配置",
    chase: "カーソルを追いかける",
    ctrl_hint: "追従中は Ctrl を押しながら操作",
    skin: "キャラクター",
    cat: "猫",
    frog: "カエル",
    rabbit: "Benjamin",
    plush: "テストガエル",
    size: "サイズ",
    speed: "走る速さ",
    speeds: ["遅い", "普通", "速い"],
    play: "マウス反応",
    mood: "PCの状態に合わせて表情変化",
    on: "オン",
    off: "オフ",
    language: "言語",
    draw_card: "単語カードを引く",
    word_book: "単語帳",
    pace: "新しい単語を学ぶ",
    review: "単語帳を復習",
    paces: [
        "集中学習",
        "5分ごと",
        "10分ごと",
        "30分ごと",
        "1時間ごと",
        "オフ",
    ],
    decks: "単語デッキ",
    deck_names: [
        "日本語 N3",
        "日本語 N2",
        "日本語 N1",
        "英語 基礎",
        "英語 中級",
        "英語 TOEFL / IELTS",
        "英語 GRE",
    ],
    new_word: "新しい単語",
    old_word: "復習",
    card_skip: "いらない",
    card_keep: "保存",
    card_speak: "再生",
    card_stop: "停止",
    card_remove: "外す",
    card_next: "次へ",
    swipe_hint: "スワイプ",
    swipe_next: "← スワイプで次へ →",
    swipe_done: "← 終わったらスワイプ →",
    card_done: "復習した",
    deck_done: "このデッキは終わりました",
    book_empty: "単語帳はまだ空です",
    no_example: "（例文はまだありません）",
    pick_word: "単語帳に追加",
    play_selected: "選択を再生",
    pick_nothing: "先にカードか説明の中の単語を選んでください",
    picked: "単語帳に追加：",
    picked_already: "もう単語帳にあります：",
    auto_off: "⟳ 自動再生",
    play_times: "再生を押すと何回読むか",
    auto_on: "自動",
    recorded: "録音：Wikimedia Commons",
    better_voice: "より自然な声を入手…",
    pick_long: "長すぎます。一度に一単語ずつ",
    no_voice: "この言語の音声がありません。システム設定で追加できます",
    book_failed: "保存できませんでした",
    update_check: "アップデートを確認",
    update_checking: "確認しています…",
    update_found: "新しいバージョンがあります：",
    update_now: "お使いのバージョン：",
    update_how: "ダウンロードして解凍し、古いほうを終了してから入れ替えてください。単語帳と設定はそのまま残ります。",
    update_newest: "最新バージョンです",
    update_own: "これは自分でビルドしたもので、バージョン番号がありません。最新の公開版は",
    update_failed: "確認できませんでした。GitHub につながらないのかもしれません。あとでもう一度お試しください",
    update_get: "ダウンロード",
    update_later: "あとで",
    ai_settings: "AI 設定",
    ai_explain: "AI にくわしく聞く",
    ai_bind_first: "（先にキーを登録）",
    ai_mode: "AI の説明スタイル",
    ai_mode_hint: "AI の説明のしかた。一度選べば大丈夫です",
    ai_custom: "自分で書く",
    ai_ask: "送信",
    ai_hint: "この単語についてもっと聞く…",
    ai_you: "あなた：",
    ai_thinking: "考え中…",
    ai_no_key: "キーが未登録です。「AI 設定」で登録してください",
    ai_locked: "キーは読み取れませんでした。再試行して「常に許可」を押すか、貼り直してください",
    ai_bad_key: "キーが正しくありません。もう一度コピーしてください",
    ai_quota: "利用枠を超えたか、質問が速すぎます。少し待ってください",
    ai_network: "接続できません。ネットワークを確認してください",
    ai_search_refused: "このキーではニュースを検索できません。Google は課金の有効化（毎月 5,000 回まで検索無料）、OpenAI は残高が必要です。質問が速すぎる場合もあります",
    ai_search_note: "直近1か月のニュースを検索。課金を有効にしたキーが必要です",
    ai_failed: "うまくいきませんでした",
    ai_long: "長すぎます。短くしてください",
    ai_steps: "1. 申請ページを開き、ログインして API キーを作成\n2. キーをコピーして下に貼り付け\n3.「テストして保存」を押す",
    ai_open_page: "申請ページを開く",
    ai_test: "テストして保存",
    ai_testing: "テスト中…",
    ai_bound: "登録済み。キーはシステムが暗号化してこのパソコンに保存",
    ai_unbound: "未登録",
    ai_forget: "キーを削除",
    ai_style: "説明スタイル",
    ai_default: "（標準・最安）",
    ai_custom_hint: "どう説明してほしいかを書いてください。例：やさしい日本語で説明し、仕事で使える例文を三つ。",
    ai_privacy_google: "AI を使ったときだけ、単語・例文・質問を送信します。Google の無料枠の内容は製品改善に使われ、人が確認することもあります。個人情報や機密は入力しないでください。",
    ai_privacy_openai: "AI を使ったときだけ、単語・例文・質問を送信します。料金はご自身の OpenAI アカウントに請求されます。残高を確認してください。",
    ai_styles: [
        (
            "試験対策",
            "試験を受ける人向けに説明してください（日本語は JLPT、英語は TOEFL・IELTS）。順に：【意味】品詞とよく出る意味、【出題ポイント】接続・コロケーション・前置詞、【まぎらわしい語】二、三語と見分け方、【例文】二つ、【ミニテスト】本番に近い四択を一問、答えと理由は最後に。全体で 400 字以内。",
        ),
        (
            "物語",
            "この単語が覚えられる短い物語を作ってください。順に：【物語】学んでいる言語で短い文を六〜八つ。簡単で面白く、始まりと終わりがあり、この単語よりやさしい言葉を使う。一文ごとに改行し、次の行に訳を書く。この単語を自然に三回以上使い（活用してよい）、毎回「」で囲む。【意味】物語の中での意味を一文で。【覚え方】場面と単語を結びつける一文。全体で 450 字以内。「もう一つ」と言われたら、まったく違う物語にする。",
        ),
        (
            "会話",
            "この単語を使った自然な会話を書いてください。順に：【場面】誰がどこで話しているか、二人の関係を一文で。【会話】A と B の八行のやりとりを、学んでいる言語の話し言葉で。一文ごとに改行し、次の行に訳を書く。この単語を自然に二回以上使い（活用してよい）、毎回「」で囲む。【ニュアンス】誰に使えるか、話し言葉か書き言葉かを一文で。【あなたの番】最後に A がユーザーに一つ質問し、この単語で答えてもらう。答えが来たら、まず直すとよい点を一、二文で伝え、そのまま A として一、二文ずつ会話を続ける。最初の回答は全体で 450 字以内。",
        ),
        (
            "発音くわしく",
            "聞き取れて自然に話せるようになりたい人向けに発音を説明してください。順に：【単語】発音記号か仮名、強勢かアクセント、間違えやすい点。アクセントが不確かなときはそう書く。【例文】日常の短い文を三つ、それぞれ四行で：文だけの行、「ゆっくり：」一語ずつの音、「実際：」つなげて話すときの音（つながりは ‿ で示す）、「変化：」どこがつながり、弱まり、消え、同化するかとその理由。英語は弱形・連結・はじき音・脱落、日本語は音便・促音・長音・母音の無声化・「ん」の変化・話し言葉の縮約に注意。【まねして】練習の文を一つ、区切る場所も。英語は IPA、日本語は仮名で。全体で 500 字以内。",
        ),
        (
            "ニュース",
            "この単語が使われている直近 1 か月のニュースを検索し、それを使って単語を説明してください。二、三本選び、それぞれ順に：【ニュース】媒体・日付・見出し、【内容】一文で、【使い方】その記事と同じ使い方で、学んでいる言語の自作の例文を一つ。単語を「」で囲み、次の行に訳を書く、【ポイント】ここでの意味・コロケーション・ニュアンス。引用は見出しかごく短い部分だけにし、長く写さない。最後に【まとめ】ニュースで一番多い使い方を一文で。見つからなければそう書き、よくある活用形で探してもよい。全体で 450 字以内。",
        ),
    ],
    show_all: "表情を全部見る",
    trick: "芸を見せて",
    scoot: "おしりずり",
    reset: "画面右下に戻す",
    exit: "モニを終了",
    usage: "使い方",
    failed: "エラー",
    already_running: "モニはすでに起動しています",
    mouse_off: "マウス反応を利用できません",
    window_failed: "画面の更新に失敗しました",
    cat_failed: "猫の描画に失敗しました",
    smear_failed: "跡の描画に失敗しました",
    icon_failed: "メニューバーアイコンの作成に失敗しました",
    zoo: crate::zoo::words::JA,
};

static LANG: AtomicU8 = AtomicU8::new(Lang::En as u8);

impl Text {
    /// 多久复习一个，顺序同 `Pace::REVIEW`。
    pub fn review_paces(&self) -> &[&'static str] {
        &self.paces[1..]
    }
}

impl Lang {
    pub const ALL: [Self; 3] = [Self::Zh, Self::En, Self::Ja];

    /// 供菜单切换时显示的自称，不随当前界面语言变化。
    pub const fn native_name(self) -> &'static str {
        match self {
            Self::Zh => "中文",
            Self::En => "English",
            Self::Ja => "日本語",
        }
    }

    /// 存进设置文件的写法，`try_from_tag` 认得。
    pub const fn tag(self) -> &'static str {
        match self {
            Self::Zh => "zh",
            Self::En => "en",
            Self::Ja => "ja",
        }
    }

    pub const fn to_code(self) -> u32 {
        self as u32
    }

    pub const fn from_code(code: u32) -> Option<Self> {
        match code {
            0 => Some(Self::Zh),
            1 => Some(Self::En),
            2 => Some(Self::Ja),
            _ => None,
        }
    }

    /// 识别 `zh-CN`、`ja_JP.UTF-8`、`en` 等 BCP-47 / POSIX 语言标签；不支持的返回 `None`。
    pub fn try_from_tag(tag: &str) -> Option<Self> {
        let main = tag
            .trim()
            .split(['-', '_', '.', '@'])
            .next()
            .unwrap_or_default();
        match main.to_ascii_lowercase().as_str() {
            "zh" => Some(Self::Zh),
            "en" => Some(Self::En),
            "ja" => Some(Self::Ja),
            _ => None,
        }
    }

    /// 从单个语言代码识别，不认识时回退为英文。
    pub fn from_tag(tag: &str) -> Self {
        Self::try_from_tag(tag).unwrap_or(Self::En)
    }

    /// 按系统首选语言列表顺序匹配第一个受支持的语言，全都不匹配时回退为英文。
    pub fn from_preferred<'a>(tags: impl IntoIterator<Item = &'a str>) -> Self {
        tags.into_iter()
            .find_map(Self::try_from_tag)
            .unwrap_or(Self::En)
    }

    pub const fn text(self) -> &'static Text {
        match self {
            Self::Zh => &ZH,
            Self::En => &EN,
            Self::Ja => &JA,
        }
    }
}

/// 启动时解析 `--lang <tag>` / `--lang=<tag>` 并定下初始语言，返回去掉语言选项后的其余参数。
///
/// 传入缺少值或无法识别的 `--lang` 时会先按系统语言设置界面文字，再返回 `None`。
pub fn start<'a>(args: &[&'a str], system: Lang) -> Option<Vec<&'a str>> {
    let mut chosen = system;
    let mut rest = Vec::with_capacity(args.len());
    let mut iter = args.iter().copied();
    while let Some(arg) = iter.next() {
        if arg == "--lang" {
            let Some(tag) = iter.next() else {
                set_lang(system);
                return None;
            };
            let Some(parsed) = Lang::try_from_tag(tag) else {
                set_lang(system);
                return None;
            };
            chosen = parsed;
        } else if let Some(tag) = arg.strip_prefix("--lang=") {
            let Some(parsed) = Lang::try_from_tag(tag) else {
                set_lang(system);
                return None;
            };
            chosen = parsed;
        } else {
            rest.push(arg);
        }
    }
    set_lang(chosen);
    Some(rest)
}

/// 运行时切换当前语言。
pub fn set_lang(lang: Lang) {
    LANG.store(lang as u8, Ordering::Relaxed);
}

/// 当前语言，还没设置时为英文。
pub fn lang() -> Lang {
    match LANG.load(Ordering::Relaxed) {
        0 => Lang::Zh,
        2 => Lang::Ja,
        _ => Lang::En,
    }
}

pub fn text() -> &'static Text {
    lang().text()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_languages_map_to_the_three_we_have() {
        for (tag, lang) in [
            ("zh-CN", Some(Lang::Zh)),
            ("zh-Hant-TW", Some(Lang::Zh)),
            ("zh_HK.UTF-8", Some(Lang::Zh)),
            ("ja-JP", Some(Lang::Ja)),
            ("JA", Some(Lang::Ja)),
            ("en-GB", Some(Lang::En)),
            ("fr-FR", None),
            ("", None),
        ] {
            assert_eq!(Lang::try_from_tag(tag), lang, "{tag}");
        }
        assert_eq!(Lang::from_tag("fr-FR"), Lang::En);
        assert_eq!(Lang::from_preferred(["ko-KR", "ja-JP", "en-US"]), Lang::Ja);
        assert_eq!(Lang::from_preferred(["de-DE", "zh-Hans-CN"]), Lang::Zh);
        assert_eq!(Lang::from_preferred(["fr-FR", "de-DE"]), Lang::En);
    }

    #[test]
    fn a_language_can_be_forced_from_the_command_line_or_switched_at_runtime() {
        assert_eq!(
            start(&["--lang", "ja", "--self-test"], Lang::Zh),
            Some(vec!["--self-test"])
        );
        assert_eq!(lang(), Lang::Ja);

        assert_eq!(
            start(&["--self-test", "--lang=zh-CN"], Lang::En),
            Some(vec!["--self-test"])
        );
        assert_eq!(lang(), Lang::Zh);

        assert!(start(&["--lang", "fr"], Lang::Ja).is_none());
        assert_eq!(lang(), Lang::Ja);

        assert!(start(&["--lang"], Lang::Zh).is_none());
        assert_eq!(lang(), Lang::Zh);

        set_lang(Lang::En);
        assert_eq!(lang(), Lang::En);
        for l in Lang::ALL {
            assert_eq!(Lang::from_code(l.to_code()), Some(l));
        }
        assert_eq!(Lang::from_code(99), None);
    }

    /// 中文菜单文案保持用户定稿，改动前先确认。
    #[test]
    fn chinese_wording_is_frozen() {
        let t = Lang::Zh.text();
        assert_eq!(
            [
                t.app_name,
                t.short_name,
                t.tip,
                t.follow_mode,
                t.stay,
                t.chase,
                t.ctrl_hint,
                t.skin,
                t.cat,
                t.frog,
                t.rabbit,
                t.plush,
                t.size,
                t.speed,
                t.speeds[0],
                t.speeds[1],
                t.speeds[2],
                t.play,
                t.mood,
                t.on,
                t.off,
                t.language,
                t.draw_card,
                t.word_book,
                t.pace,
                t.review,
                t.decks,
                t.ai_settings,
                t.better_voice,
                t.update_check,
                t.show_all,
                t.trick,
                t.scoot,
                t.reset,
                t.exit,
            ],
            [
                "墨霓",
                "墨",
                "墨霓（右键/左键打开菜单）",
                "跟随模式",
                "自由放置",
                "鼠标跟随奔跑",
                "跟随时按住 Ctrl 才能点和拖",
                "角色",
                "小猫",
                "青蛙",
                "班傑明",
                "测试蛙",
                "大小",
                "奔跑速度",
                "慢",
                "中",
                "快",
                "鼠标互动",
                "随电脑状态变表情",
                "开",
                "关",
                "语言",
                "抽一张单词卡",
                "单词本",
                "学新单词",
                "复习单词本",
                "词库",
                "AI 设置",
                "下载更自然的声音…",
                "检查更新",
                "演一遍表情",
                "表演才艺",
                "蹭屁股",
                "重置到右下角任务栏",
                "退出精灵",
            ]
        );
    }
}

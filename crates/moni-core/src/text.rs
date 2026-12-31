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
};

static LANG: AtomicU8 = AtomicU8::new(Lang::En as u8);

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
                "演一遍表情",
                "表演才艺",
                "蹭屁股",
                "重置到右下角任务栏",
                "退出精灵",
            ]
        );
    }
}

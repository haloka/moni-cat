//! 换角色：每个角色一套自己的画面和图标，动作规则共用。
//!
//! 各套素材的帧数和顺序必须一致，见 `brain::Frame::index`。

use crate::text::Text;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u8)]
pub enum Skin {
    #[default]
    Cat = 0,
    Frog = 1,
    Rabbit = 2,
}

impl Skin {
    pub const ALL: [Self; 3] = [Self::Cat, Self::Frog, Self::Rabbit];

    pub const fn to_code(self) -> u32 {
        self as u32
    }

    pub const fn from_code(code: u32) -> Option<Self> {
        match code {
            0 => Some(Self::Cat),
            1 => Some(Self::Frog),
            2 => Some(Self::Rabbit),
            _ => None,
        }
    }

    /// 菜单里显示的名字。
    pub const fn label(self, t: &Text) -> &'static str {
        match self {
            Self::Cat => t.cat,
            Self::Frog => t.frog,
            Self::Rabbit => t.rabbit,
        }
    }

    /// 每帧：PNG 数据，左上角相对脚底中点的位置。
    pub fn frames(self) -> &'static [(&'static [u8], i32, i32)] {
        match self {
            Self::Cat => crate::frames::frames(),
            Self::Frog => crate::frog_frames::frames(),
            Self::Rabbit => crate::rabbit_frames::frames(),
        }
    }

    /// 托盘图标：猫由 s2-assets/tools/icon.py 生成，青蛙由 frog.py、兔子由 rabbit.py 生成。
    pub const fn tray_png(self) -> &'static [u8] {
        match self {
            Self::Cat => include_bytes!("../assets/tray.png"),
            Self::Frog => include_bytes!("../assets/tray_frog.png"),
            Self::Rabbit => include_bytes!("../assets/tray_rabbit.png"),
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        match name {
            "cat" => Some(Self::Cat),
            "frog" => Some(Self::Frog),
            "rabbit" => Some(Self::Rabbit),
            _ => None,
        }
    }
}

/// 解析 `--skin <名字>` / `--skin=<名字>`，返回初始角色和其余参数；缺少值或不认识时返回 `None`。
pub fn start<'a>(args: &[&'a str]) -> Option<(Skin, Vec<&'a str>)> {
    let mut skin = Skin::default();
    let mut rest = Vec::with_capacity(args.len());
    let mut iter = args.iter().copied();
    while let Some(arg) = iter.next() {
        if arg == "--skin" {
            skin = Skin::from_name(iter.next()?)?;
        } else if let Some(name) = arg.strip_prefix("--skin=") {
            skin = Skin::from_name(name)?;
        } else {
            rest.push(arg);
        }
    }
    Some((skin, rest))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skin_can_be_chosen_from_the_command_line() {
        assert_eq!(start(&[]), Some((Skin::Cat, vec![])));
        assert_eq!(
            start(&["--skin", "frog", "--self-test"]),
            Some((Skin::Frog, vec!["--self-test"]))
        );
        assert_eq!(start(&["--skin=rabbit"]), Some((Skin::Rabbit, vec![])));
        assert_eq!(start(&["--skin=cat"]), Some((Skin::Cat, vec![])));
        assert_eq!(start(&["--skin", "dog"]), None);
        assert_eq!(start(&["--skin"]), None);
        for s in Skin::ALL {
            assert_eq!(Skin::from_code(s.to_code()), Some(s));
        }
        assert_eq!(Skin::from_code(9), None);
    }
}

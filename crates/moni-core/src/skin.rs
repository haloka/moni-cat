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
    /// 测试蛙：毛绒玩偶，像人一样站着。
    Plush = 3,
}

impl Skin {
    pub const ALL: [Self; 4] = [Self::Cat, Self::Frog, Self::Rabbit, Self::Plush];

    pub const fn to_code(self) -> u32 {
        self as u32
    }

    pub const fn from_code(code: u32) -> Option<Self> {
        match code {
            0 => Some(Self::Cat),
            1 => Some(Self::Frog),
            2 => Some(Self::Rabbit),
            3 => Some(Self::Plush),
            _ => None,
        }
    }

    /// 菜单里显示的名字。
    pub const fn label(self, t: &Text) -> &'static str {
        match self {
            Self::Cat => t.cat,
            Self::Frog => t.frog,
            Self::Rabbit => t.rabbit,
            Self::Plush => t.plush,
        }
    }

    /// 每帧：PNG 数据，左上角相对脚底中点的位置。才艺排在其他画面后面。
    pub fn frame(self, index: usize) -> (&'static [u8], i32, i32) {
        let main = self.frames();
        match index.checked_sub(main.len()) {
            None => main[index],
            Some(i) => self.tricks()[i],
        }
    }

    pub fn count(self) -> usize {
        self.frames().len() + self.tricks().len()
    }

    /// 这个角色自己的专属动作，依次是第几张、停多少毫秒。内容由素材脚本决定，可以没有。
    pub const fn specials(self) -> &'static [&'static [(u8, u32)]] {
        match self {
            Self::Cat => crate::trick_frames::CAT_SPECIALS,
            Self::Frog => crate::trick_frames::FROG_SPECIALS,
            Self::Rabbit => crate::trick_frames::RABBIT_SPECIALS,
            Self::Plush => crate::trick_frames::PLUSH_SPECIALS,
        }
    }

    /// 眼珠能转多远，按 `Frame::eyes` 的几成算：眼白小的角色，眼珠不能转到外面去。
    pub const fn gaze(self) -> f64 {
        match self {
            Self::Plush => 0.45,
            _ => 1.0,
        }
    }

    fn tricks(self) -> &'static [(&'static [u8], i32, i32)] {
        match self {
            Self::Cat => crate::trick_frames::cat(),
            Self::Frog => crate::trick_frames::frog(),
            Self::Rabbit => crate::trick_frames::rabbit(),
            Self::Plush => crate::trick_frames::plush(),
        }
    }

    fn frames(self) -> &'static [(&'static [u8], i32, i32)] {
        match self {
            Self::Cat => crate::frames::frames(),
            Self::Frog => crate::frog_frames::frames(),
            Self::Rabbit => crate::rabbit_frames::frames(),
            Self::Plush => crate::plush_frames::frames(),
        }
    }

    /// 托盘图标：猫由 s2-assets/tools/icon.py 生成，青蛙由 frog.py、兔子由 rabbit.py、测试蛙由 plush.py 生成。
    pub const fn tray_png(self) -> &'static [u8] {
        match self {
            Self::Cat => include_bytes!("../assets/tray.png"),
            Self::Frog => include_bytes!("../assets/tray_frog.png"),
            Self::Rabbit => include_bytes!("../assets/tray_rabbit.png"),
            Self::Plush => include_bytes!("../assets/tray_plush.png"),
        }
    }

    /// 命令行和设置文件里的名字。
    pub const fn name(self) -> &'static str {
        match self {
            Self::Cat => "cat",
            Self::Frog => "frog",
            Self::Rabbit => "rabbit",
            Self::Plush => "plush",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.name() == name)
    }
}

/// 解析 `--skin <名字>` / `--skin=<名字>`，返回初始角色和其余参数；没写就用 `saved`。缺少值或不认识时返回 `None`。
pub fn start<'a>(args: &[&'a str], saved: Skin) -> Option<(Skin, Vec<&'a str>)> {
    let mut skin = saved;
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
        assert_eq!(start(&[], Skin::Cat), Some((Skin::Cat, vec![])));
        assert_eq!(
            start(&["--skin", "frog", "--self-test"], Skin::Cat),
            Some((Skin::Frog, vec!["--self-test"]))
        );
        assert_eq!(
            start(&["--skin=rabbit"], Skin::Cat),
            Some((Skin::Rabbit, vec![]))
        );
        assert_eq!(
            start(&["--skin=plush"], Skin::Cat),
            Some((Skin::Plush, vec![]))
        );
        assert_eq!(start(&["--skin=cat"], Skin::Cat), Some((Skin::Cat, vec![])));
        assert_eq!(start(&["--skin", "dog"], Skin::Cat), None);
        assert_eq!(start(&["--skin"], Skin::Cat), None);
        assert_eq!(start(&[], Skin::Frog), Some((Skin::Frog, vec![])));
        assert_eq!(
            start(&["--skin=cat"], Skin::Frog),
            Some((Skin::Cat, vec![]))
        );
        for s in Skin::ALL {
            assert_eq!(Skin::from_code(s.to_code()), Some(s));
        }
        assert_eq!(Skin::from_code(9), None);
    }
}

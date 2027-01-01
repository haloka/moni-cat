//! 动物园的发射键：默认同时按住 Control 和 Option，也可以改成右边的 Option。
//!
//! 只看这几个键按没按着，以及一共敲了几下键盘，不知道敲的是哪个键。

use moni_core::zoo::game::Fire;

/// 这一刻的键盘。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Keys {
    pub control: bool,
    pub option: bool,
    pub right_option: bool,
    /// Command 或 Shift 按着。
    pub others: bool,
    /// 开机以来敲了几下，只用来比较有没有变。
    pub strokes: u32,
}

/// 一个键从按下到松开。
#[derive(Debug, Default)]
pub struct Trigger {
    down: bool,
    /// 这次按着时碰过别的键，当作快捷键。
    spoiled: bool,
    strokes: u32,
}

impl Trigger {
    pub fn poll(&mut self, right_key: bool, keys: &Keys) -> Fire {
        let down = if right_key {
            keys.right_option
        } else {
            keys.control && keys.option
        };
        match (std::mem::replace(&mut self.down, down), down) {
            (false, true) => {
                self.strokes = keys.strokes;
                self.spoiled = keys.others;
                if self.spoiled {
                    Fire::None
                } else {
                    Fire::Press
                }
            }
            (true, true) => {
                if !self.spoiled && (keys.others || keys.strokes != self.strokes) {
                    self.spoiled = true;
                    return Fire::Cancel;
                }
                Fire::None
            }
            // 两次查看之间敲的键也算。
            (true, false) if !self.spoiled && keys.strokes == self.strokes => Fire::Release,
            (true, false) if !self.spoiled => Fire::Cancel,
            _ => Fire::None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const UP: Keys = Keys {
        control: false,
        option: false,
        right_option: false,
        others: false,
        strokes: 7,
    };
    const DOWN: Keys = Keys {
        control: true,
        option: true,
        ..UP
    };

    #[test]
    fn a_shortcut_that_starts_with_the_fire_key_is_not_a_shot() {
        let mut t = Trigger::default();
        let mut see = |k: Keys| t.poll(false, &k);
        assert_eq!(
            see(Keys {
                option: false,
                ..DOWN
            }),
            Fire::None
        );
        assert_eq!(see(DOWN), Fire::Press);
        assert_eq!(see(DOWN), Fire::None);
        assert_eq!(see(UP), Fire::Release);
        assert_eq!(see(UP), Fire::None);

        // Control+Option+方向键是很多窗口工具的快捷键。
        assert_eq!(see(DOWN), Fire::Press);
        let typed = Keys { strokes: 8, ..DOWN };
        assert_eq!(see(typed), Fire::Cancel);
        assert_eq!(see(typed), Fire::None);
        assert_eq!(see(Keys { strokes: 8, ..UP }), Fire::None);

        // 敲完马上松开，中间没来得及看。
        assert_eq!(see(DOWN), Fire::Press);
        assert_eq!(see(Keys { strokes: 8, ..UP }), Fire::Cancel);

        // 连着 Command 一起按的不算。
        let others = true;
        assert_eq!(see(Keys { others, ..DOWN }), Fire::None);
        assert_eq!(see(DOWN), Fire::None);
        assert_eq!(see(UP), Fire::None);
        assert_eq!(see(DOWN), Fire::Press);
        assert_eq!(see(Keys { others, ..DOWN }), Fire::Cancel);
    }

    #[test]
    fn the_right_option_key_works_alone_when_chosen() {
        let right = Keys {
            option: true,
            right_option: true,
            ..UP
        };
        let mut t = Trigger::default();
        assert_eq!(t.poll(false, &right), Fire::None);
        assert_eq!(t.poll(true, &right), Fire::Press);
        assert_eq!(t.poll(true, &UP), Fire::Release);
        assert_eq!(t.poll(true, &DOWN), Fire::None);
    }
}

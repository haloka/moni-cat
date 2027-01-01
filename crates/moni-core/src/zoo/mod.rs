//! 动物园：几台电脑上的宠物在一起打架。这里全是纯计算，不碰窗口和网络。
//!
//! 没有主机：每台电脑只管自己的动物，挨没挨打由挨打的那台说了算，再告诉大家。
//! 数值从 `docs/zoo/engine.js` 移植过来，玩法见 `docs/zoo/README.md`。

pub mod bot;
pub mod game;
pub mod level;
pub mod paint;
pub mod rules;
pub mod show;
pub mod view;
pub mod wire;
pub mod words;

#[cfg(test)]
mod battle;

/// 成员在房间里的编号，从 1 开始，离开以后也不给别人用。
pub type No = u32;

//! 乐句排列风格（osu new-combo = 乐句边界，每个乐句掷一种风格；
//! 顺序有意义：加权掷骰按下标索引这些表）

pub(crate) struct Style {
    pub(crate) red: &'static [i32],
    pub(crate) blue: &'static [i32],
    pub(crate) bias: i32,
    pub(crate) dbl: &'static [(i32, i32)],
}

pub const STYLE_NAMES: [&str; 6] = ["neutral", "high", "wide", "left", "right", "cross"];
pub(crate) const STYLE_W: [f64; 6] = [30.0, 15.0, 15.0, 15.0, 15.0, 10.0];
pub(crate) const CROSS: usize = 5; // cross 只在稀疏乐句掷出

pub(crate) static STYLES: [Style; 6] = [
    Style { red: &[0, 1], blue: &[2, 3], bias: 0, dbl: &[(1, 2), (0, 3)] }, // neutral
    Style { red: &[0, 1], blue: &[2, 3], bias: 1, dbl: &[(1, 2), (0, 3)] }, // high
    Style { red: &[0], blue: &[3], bias: 0, dbl: &[(0, 3)] },               // wide
    Style { red: &[0, 1], blue: &[1, 2], bias: 0, dbl: &[(0, 1)] },         // left
    Style { red: &[1, 2], blue: &[2, 3], bias: 0, dbl: &[(2, 3)] },         // right
    Style { red: &[2, 3], blue: &[0, 1], bias: 0, dbl: &[(1, 2)] },         // cross
];

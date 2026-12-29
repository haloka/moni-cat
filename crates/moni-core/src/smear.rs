//! 蹭屁股留下的印子怎么画。

use crate::brain::SCOOT_DIP;

/// 画布比印子多出的边（DIP）。
pub const MARGIN: f64 = 7.0;
pub const HALF_HEIGHT: f64 = 6.0;
const BGR: [f32; 3] = [38.0, 74.0, 118.0];

/// 画已经拖出的 `length` DIP：起头一小坨，往后越来越淡，跟着一下一下的蹭有深有浅。
pub fn draw(length: f64, dir: f64, scale: f64) -> (u32, u32, Vec<u8>) {
    let w = ((length + MARGIN * 2.0) * scale).ceil().max(1.0) as u32;
    let h = (HALF_HEIGHT * 2.0 * scale).ceil().max(1.0) as u32;
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let along = (f64::from(x) + 0.5) / scale - MARGIN;
            let along = if dir > 0.0 { along } else { length - along };
            let across = (f64::from(y) + 0.5) / scale - HALF_HEIGHT;
            let a = smear(along, across, length) as f32;
            let c = |i: usize| (BGR[i] * a + 0.5) as u8;
            out.extend([c(0), c(1), c(2), (a * 255.0 + 0.5) as u8]);
        }
    }
    (w, h, out)
}

/// 某一点的浓度（0～1）。`along` 从起点量起，`across` 是离中线多远。
fn smear(along: f64, across: f64, length: f64) -> f64 {
    let soft = |d: f64| {
        let t = d.clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    let blob = soft(1.4 - (along / 4.2).hypot(across / 3.0));
    let mut streak = 0.0f64;
    if along > 0.0 && along < length + 1.0 {
        let gone = along / SCOOT_DIP;
        // 每蹭一下大约 27 DIP，刚使劲的那头深一点。
        let f = (along / 27.0).fract();
        let beat = if f < 0.25 { f / 0.25 } else { (1.0 - f) / 0.75 };
        let ends = soft((length + 1.0 - along) / 5.0);
        for (center, half, seed) in [(-1.5, 1.9, 3.0), (1.3, 1.6, 11.0)] {
            let wobble = (along * 0.11 + seed).sin() * 0.7;
            let half = half * (1.0 - 0.5 * gone);
            let edge = soft((half - (across - center - wobble).abs()) / 0.9 + 0.5);
            // 横向拉长的颗粒，像没抹匀。
            let grain = (along * 0.9 + seed * 7.0).sin() * (across * 3.1 + along * 0.23).sin();
            let dense = (1.0 - 0.6 * gone) * (0.62 + 0.38 * beat) * (0.86 + 0.14 * grain);
            streak = streak.max(edge * dense * ends);
        }
    }
    blob.max(streak) * 0.82
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alpha_columns(length: f64, dir: f64) -> Vec<u32> {
        let (w, h, px) = draw(length, dir, 1.0);
        assert_eq!(px.len(), (w * h * 4) as usize);
        assert!(
            px.chunks_exact(4)
                .all(|p| p[..3].iter().all(|c| *c <= p[3]))
        );
        (0..w)
            .map(|x| {
                (0..h)
                    .map(|y| u32::from(px[((y * w + x) * 4 + 3) as usize]))
                    .sum()
            })
            .collect()
    }

    #[test]
    fn smear_is_thicker_where_it_started_and_mirrors_with_direction() {
        let right = alpha_columns(SCOOT_DIP, 1.0);
        let third = right.len() / 3;
        let sum = |s: &[u32]| s.iter().sum::<u32>();
        assert!(sum(&right[..third]) > sum(&right[third * 2..]) * 3 / 2);

        let mut left = alpha_columns(SCOOT_DIP, -1.0);
        left.reverse();
        let diff: u32 = right.iter().zip(&left).map(|(a, b)| a.abs_diff(*b)).sum();
        assert!(diff < sum(&right) / 20, "{diff}");
    }

    #[test]
    fn smear_grows_and_never_touches_the_edge_of_its_window() {
        let mut last = 0;
        for length in [2.0, 30.0, 70.0, SCOOT_DIP] {
            let (w, h, px) = draw(length, 1.0, 1.5);
            let alpha = |x: u32, y: u32| px[((y * w + x) * 4 + 3) as usize];
            assert!(
                (0..w).all(|x| alpha(x, 0) == 0 && alpha(x, h - 1) == 0),
                "{length}"
            );
            assert!(
                (0..h).all(|y| alpha(0, y) == 0 && alpha(w - 1, y) == 0),
                "{length}"
            );
            let total: u32 = px.chunks_exact(4).map(|p| u32::from(p[3])).sum();
            assert!(total > last);
            last = total;
        }
    }
}

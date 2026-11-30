//! A note played faster or slower at its own pitch, as a browser's audio element plays it (`preservesPitch`): WSOLA,
//! windows of the input overlapped at a steady pace in the output, each taken from where it best continues the one
//! before, within a few milliseconds of where the speed puts it.

const WINDOW: usize = 1024;
const HOP: usize = WINDOW / 2;
const SEEK: usize = 256;

/// `input` at `rate` times its speed (0.5 to 2), its pitch kept.
pub fn stretch(input: &[f32], rate: f32) -> Vec<f32> {
    if (rate - 1.).abs() < 1e-3 || input.len() < WINDOW * 2 {
        return input.to_vec();
    }
    let window: Vec<f32> = (0..WINDOW).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / WINDOW as f32).cos()).collect();
    let frames = ((input.len() as f32 / rate) as usize).saturating_sub(WINDOW) / HOP + 1;
    let mut out = vec![0.0f32; frames * HOP + WINDOW];
    let mut prev: usize = 0;
    for k in 0..frames {
        let nominal = (k as f32 * HOP as f32 * rate) as usize;
        let pos = if k == 0 {
            0
        } else {
            // What follows the last window naturally, and the offset round the nominal place most like it.
            let natural = prev + HOP;
            let lo = nominal.saturating_sub(SEEK);
            let hi = (nominal + SEEK).min(input.len().saturating_sub(WINDOW));
            let mut best = nominal.min(hi);
            let mut best_score = f32::MIN;
            if natural + HOP <= input.len() {
                let mut at = lo;
                while at <= hi {
                    let score: f32 = (0..HOP).step_by(4).map(|i| input[at + i] * input[natural + i]).sum();
                    if score > best_score {
                        best_score = score;
                        best = at;
                    }
                    at += 2;
                }
            }
            best
        };
        if pos + WINDOW > input.len() {
            break;
        }
        let o = k * HOP;
        for i in 0..WINDOW {
            out[o + i] += input[pos + i] * window[i];
        }
        prev = pos;
    }
    out.truncate(((input.len() as f32 / rate) as usize).min(out.len()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The period of a signal, from where it first crosses zero upwards again.
    fn period(s: &[f32]) -> f32 {
        let ups: Vec<usize> = (1..s.len()).filter(|&i| s[i - 1] < 0. && s[i] >= 0.).collect();
        (ups[ups.len() - 1] - ups[1]) as f32 / (ups.len() - 2) as f32
    }

    #[test]
    fn a_faster_note_is_shorter_at_its_pitch() {
        let tone: Vec<f32> = (0..48_000).map(|i| (i as f32 * 300. * std::f32::consts::TAU / 48_000.).sin()).collect();
        for rate in [0.5, 1.5, 2.0] {
            let out = stretch(&tone, rate);
            let want = 48_000. / rate;
            assert!((out.len() as f32 - want).abs() < 1100., "{rate}: {}", out.len());
            let p = period(&out[2000..out.len() - 2000]);
            assert!((p - 160.).abs() < 2., "{rate}: period {p}");
        }
        assert_eq!(stretch(&tone, 1.0).len(), 48_000);
    }
}

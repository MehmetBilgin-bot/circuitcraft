use serde::{Deserialize, Serialize};

/// Time-dependent value of an independent source.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Waveform {
    Dc {
        value: f64,
    },
    Pulse {
        v1: f64,
        v2: f64,
        delay: f64,
        rise: f64,
        fall: f64,
        width: f64,
        period: f64,
    },
    Sine {
        offset: f64,
        amplitude: f64,
        freq: f64,
        delay: f64,
        damping: f64,
    },
}

impl Waveform {
    pub fn dc(value: f64) -> Self {
        Self::Dc { value }
    }

    /// Value at time `t` (seconds).
    pub fn value_at(&self, t: f64) -> f64 {
        match *self {
            Self::Dc { value } => value,
            Self::Pulse {
                v1,
                v2,
                delay,
                rise,
                fall,
                width,
                period,
            } => {
                if t < delay {
                    return v1;
                }
                let mut tt = t - delay;
                if period > 0.0 {
                    tt %= period;
                }
                if tt < rise {
                    v1 + (v2 - v1) * tt / rise
                } else if tt < rise + width {
                    v2
                } else if tt < rise + width + fall {
                    v2 + (v1 - v2) * (tt - rise - width) / fall
                } else {
                    v1
                }
            }
            Self::Sine {
                offset,
                amplitude,
                freq,
                delay,
                damping,
            } => {
                if t < delay {
                    offset
                } else {
                    let td = t - delay;
                    offset
                        + amplitude
                            * (-td * damping).exp()
                            * (std::f64::consts::TAU * freq * td).sin()
                }
            }
        }
    }

    /// Value used for DC operating point analysis.
    pub fn dc_value(&self) -> f64 {
        self.value_at(0.0)
    }

    pub fn params(&self) -> Vec<f64> {
        match *self {
            Self::Dc { value } => vec![value],
            Self::Pulse {
                v1,
                v2,
                delay,
                rise,
                fall,
                width,
                period,
            } => vec![v1, v2, delay, rise, fall, width, period],
            Self::Sine {
                offset,
                amplitude,
                freq,
                delay,
                damping,
            } => vec![offset, amplitude, freq, delay, damping],
        }
    }

    /// Slope discontinuities in `[0, tstop]`, used as forced time points.
    /// Returns at most `limit` points.
    pub fn breakpoints(&self, tstop: f64, limit: usize) -> Vec<f64> {
        let mut out = Vec::new();
        if let Self::Pulse {
            delay,
            rise,
            fall,
            width,
            period,
            ..
        } = *self
        {
            let corners = [0.0, rise, rise + width, rise + width + fall];
            let mut base = delay;
            loop {
                for c in corners {
                    let t = base + c;
                    if t <= tstop && out.len() < limit {
                        out.push(t);
                    }
                }
                if period <= 0.0 || base > tstop || out.len() >= limit {
                    break;
                }
                base += period;
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pulse_shape() {
        let p = Waveform::Pulse {
            v1: 0.0,
            v2: 5.0,
            delay: 1.0,
            rise: 1.0,
            fall: 1.0,
            width: 2.0,
            period: 0.0,
        };
        assert_eq!(p.value_at(0.5), 0.0);
        assert_eq!(p.value_at(1.5), 2.5);
        assert_eq!(p.value_at(3.0), 5.0);
        assert_eq!(p.value_at(4.5), 2.5);
        assert_eq!(p.value_at(10.0), 0.0);
        assert_eq!(p.breakpoints(100.0, 10), vec![1.0, 2.0, 4.0, 5.0]);
    }
}

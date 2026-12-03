//! Numerical routines shared by scoring, reporting and calibration.

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
};

unsafe extern "C" {
    fn pow(base: f64, exponent: f64) -> f64;
}

pub(crate) fn power(base: f64, exponent: f64) -> f64 {
    // Use the platform's power operation for both fixed and variable exponents.
    unsafe { pow(base, exponent) }
}

thread_local! {
    static BINOMIAL_CACHE: RefCell<HashMap<(usize, usize, u64), f64>> =
        RefCell::new(HashMap::new());
    static NORMAL_CACHE: Cell<Option<(u64, f64)>> = const { Cell::new(None) };
}

pub(crate) fn binomial_upper(errors: usize, count: usize, confidence: f64) -> f64 {
    if count == 0 || errors == count {
        return 1.0;
    }
    let log_alpha = (1.0 - confidence).ln();
    if errors == 0 {
        return -(log_alpha / count as f64).exp_m1();
    }
    let key = (errors, count, confidence.to_bits());
    if let Some(cached) = BINOMIAL_CACHE.with_borrow(|cache| cache.get(&key).copied()) {
        return cached;
    }
    let complement = count - errors;
    let short = errors.min(complement);
    // log C(n, k) from its product formula, taking the shorter side by symmetry.
    let log_combinations =
        compensated_sum((1..=short).map(|k| ((count - short) as f64 / k as f64).ln_1p()));
    let (mut low, mut high) = (errors as f64 / count as f64, 1.0);
    for _ in 0..70 {
        let p = low.midpoint(high);
        if p == low || p == high {
            break;
        }
        // At p >= k/n the largest term in P(X <= k) is the mass at k.
        // Scale by that mass before summing the tail to avoid underflow.
        let log_mass = log_combinations + errors as f64 * p.ln() + complement as f64 * (-p).ln_1p();
        let odds = (1.0 - p) / p;
        let mut relative_mass = 1.0;
        let tail = compensated_sum(
            std::iter::once(1.0).chain((1..=errors).rev().map_while(|k| {
                relative_mass *= (k as f64 / (count - k + 1) as f64) * odds;
                (relative_mass > 0.0).then_some(relative_mass)
            })),
        );
        if log_mass + tail.ln() > log_alpha {
            low = p;
        } else {
            high = p;
        }
    }
    let result = low.midpoint(high);
    BINOMIAL_CACHE.with_borrow_mut(|cache| {
        if cache.len() >= 32768 {
            cache.clear();
        }
        cache.insert(key, result);
    });
    result
}

// Neumaier summation retains the low-order bits lost at each addition.
#[derive(Default)]
pub(crate) struct CompensatedSum {
    sum: f64,
    correction: f64,
}

impl CompensatedSum {
    pub(crate) fn add(&mut self, value: f64) {
        let next = self.sum + value;
        self.correction += if self.sum.abs() >= value.abs() {
            (self.sum - next) + value
        } else {
            (value - next) + self.sum
        };
        self.sum = next;
    }

    pub(crate) fn with_finite_correction(self) -> f64 {
        if self.correction != 0.0 && self.correction.is_finite() {
            self.sum + self.correction
        } else {
            self.sum
        }
    }
}

impl std::iter::Sum<f64> for CompensatedSum {
    fn sum<I: Iterator<Item = f64>>(values: I) -> Self {
        let mut total = Self::default();
        for value in values {
            total.add(value);
        }
        total
    }
}

pub(crate) fn compensated_sum(values: impl IntoIterator<Item = f64>) -> f64 {
    let total = values.into_iter().sum::<CompensatedSum>();
    total.sum + total.correction
}

/// Search and benchmark totals preserve an infinite sum when correction overflows.
pub(crate) fn sum_with_finite_correction(values: impl IntoIterator<Item = f64>) -> f64 {
    values
        .into_iter()
        .sum::<CompensatedSum>()
        .with_finite_correction()
}

pub(crate) fn thousands(value: impl ToString) -> String {
    let number = value.to_string();
    let mut grouped = String::with_capacity(number.len() + number.len() / 3);
    for (i, digit) in number.chars().enumerate() {
        if i > 0 && (number.len() - i).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

pub(crate) fn round(value: f64, digits: usize) -> f64 {
    format!("{value:.digits$}").parse().unwrap_or(value)
}

fn normal_critical_value(confidence: f64) -> f64 {
    // Invert the two-sided tail erfc(z / sqrt(2)) at the upper quantile
    // used by the Wilson interval.
    let key = confidence.to_bits();
    if let Some((_, z)) = NORMAL_CACHE.get().filter(|(cached, _)| *cached == key) {
        return z;
    }
    let tail = 2.0 * (1.0 - (1.0 + confidence) / 2.0);
    if tail == 1.0 {
        return 0.0;
    }
    let (mut low, mut high) = (0.0_f64, 10.0_f64);
    for _ in 0..70 {
        let middle = low.midpoint(high);
        if middle == low || middle == high {
            break;
        }
        if libm::erfc(middle / std::f64::consts::SQRT_2) > tail {
            low = middle;
        } else {
            high = middle;
        }
    }
    let z = low.midpoint(high);
    NORMAL_CACHE.set(Some((key, z)));
    z
}

pub(crate) fn wilson_interval(successes: usize, count: usize, confidence: f64) -> [f64; 2] {
    if count == 0 {
        return [0.0, 1.0];
    }
    let count = count as f64;
    let z = normal_critical_value(confidence);
    let p = successes as f64 / count;
    let denominator = 1.0 + z * z / count;
    let center = (p + z * z / (2.0 * count)) / denominator;
    let radius = z * ((p * (1.0 - p) + z * z / (4.0 * count)) / count).sqrt() / denominator;
    [(center - radius).max(0.0), (center + radius).min(1.0)]
}

#[cfg(test)]
mod tests {
    use super::{binomial_upper, normal_critical_value, wilson_interval};

    #[test]
    fn sums_retain_their_nonfinite_behavior() {
        let values = [1e16, 1.0, -1e16];
        assert_eq!(super::sum_with_finite_correction(values), 1.0);
        assert_eq!(super::compensated_sum(values), 1.0);
        assert_eq!(
            super::sum_with_finite_correction([f64::INFINITY]),
            f64::INFINITY
        );
        assert!(super::compensated_sum([f64::INFINITY]).is_nan());
    }

    #[test]
    fn normal_and_wilson_bounds_match_reference_values() {
        assert!((normal_critical_value(0.95) - 1.959963984540054).abs() < 2e-15);
        assert!((normal_critical_value(0.99999) - 4.417173413469023).abs() < 1e-10);
        let [low, high] = wilson_interval(0, 4, 0.95);
        assert_eq!(low, 0.0);
        assert!((high - 0.4898908364545972).abs() < 2e-15);
        assert_eq!(wilson_interval(0, 0, 0.95), [0.0, 1.0]);
    }

    #[test]
    fn binomial_upper_handles_small_samples_and_extreme_tails() {
        assert_eq!(binomial_upper(0, 0, 0.95), 1.0);
        assert_eq!(binomial_upper(4, 4, 0.95), 1.0);
        let error = binomial_upper(3, 4, 0.95) - 0.95_f64.powf(0.25);
        assert!(error.abs() < 2e-15);
        assert!((binomial_upper(1, 2, 0.95) - 0.95_f64.sqrt()).abs() < 2e-15);
        let large = binomial_upper(0, 1_000_000, 0.95);
        assert!((large - 0.0000029957277863525446).abs() < 1e-19);
        for (errors, count, confidence) in
            [(5, 50, 0.95), (2, 1_000_000, 0.99999), (991, 1000, 0.99999)]
        {
            let p = binomial_upper(errors, count, confidence);
            // Check the defining probability by summing binomial terms upward.
            // The last case is checked via the short upper-tail identity.
            let cdf = if errors < 10 {
                let mut mass = (count as f64 * (-p).ln_1p()).exp();
                let mut cdf = mass;
                for k in 1..=errors {
                    mass *= ((count - k + 1) as f64 / k as f64) * (p / (1.0 - p));
                    cdf += mass;
                }
                cdf
            } else {
                let mut mass = p.powi(count as i32);
                let mut tail = mass;
                for k in (errors + 2..=count).rev() {
                    mass *= (k as f64 / (count - k + 1) as f64) * ((1.0 - p) / p);
                    tail += mass;
                }
                1.0 - tail
            };
            assert!((cdf - (1.0 - confidence)).abs() < 1e-13);
        }
    }
}

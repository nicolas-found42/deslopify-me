use std::{cell::RefCell, collections::HashMap};

unsafe extern "C" {
    fn pow(base: f64, exponent: f64) -> f64;
}

pub(super) fn power(base: f64, exponent: f64) -> f64 {
    // CPython calls the platform's pow. Preserve that operation even when the
    // exponent is two, since optimization could otherwise substitute multiplication.
    unsafe { pow(base, exponent) }
}

// Lanczos approximation for positive integer inputs to Python's math.lgamma.
// The coefficient order and switch at 5 are significant to the result.
// Source: CPython 3.14 Modules/mathmodule.c (see CPython-LICENSE.txt).
#[allow(clippy::excessive_precision)]
fn log_gamma(x: usize) -> f64 {
    const G: f64 = 6.024680040776729583740234375;
    const NUMERATOR: [f64; 13] = [
        23531376880.410759688572007674451636754734846804940,
        42919803642.649098768957899047001988850926355848959,
        35711959237.355668049440185451547166705960488635843,
        17921034426.037209699919755754458931112671403265390,
        6039542586.3520280050642916443072979210699388420708,
        1439720407.3117216736632230727949123939715485786772,
        248874557.86205415651146038641322942321632125127801,
        31426415.585400194380614231628318205362874684987640,
        2876370.6289353724412254090516208496135991145378768,
        186056.26539522349504029498971604569928220784236328,
        8071.6720023658162106380029022722506138218516325024,
        210.82427775157934587250973392071336271166969580291,
        2.5066282746310002701649081771338373386264310793408,
    ];
    const DENOMINATOR: [f64; 13] = [
        0.0,
        39916800.0,
        120543840.0,
        150917976.0,
        105258076.0,
        45995730.0,
        13339535.0,
        2637558.0,
        357423.0,
        32670.0,
        1925.0,
        66.0,
        1.0,
    ];
    if x <= 2 {
        return 0.0;
    }
    let x = x as f64;
    let quotient = |terms: [f64; 13]| {
        if x < 5.0 {
            terms
                .into_iter()
                .rev()
                .fold(0.0, |acc, c| multiply_add(acc, x, c))
        } else {
            terms.into_iter().fold(0.0, |acc, c| acc / x + c)
        }
    };
    let result = (quotient(NUMERATOR) / quotient(DENOMINATOR)).ln() - G;
    multiply_add(x - 0.5, (x + G - 0.5).ln() - 1.0, result)
}

thread_local! {
    static BINOMIAL_CACHE: RefCell<HashMap<(usize, usize, u64), f64>> =
        RefCell::new(HashMap::new());
}

pub(super) fn binomial_upper(errors: usize, count: usize, confidence: f64) -> f64 {
    if count == 0 || errors == count {
        return 1.0;
    }
    let alpha = 1.0 - confidence;
    if errors == 0 {
        return -(alpha.ln() / count as f64).exp_m1();
    }
    let key = (errors, count, confidence.to_bits());
    if let Some(cached) = BINOMIAL_CACHE.with_borrow(|cache| cache.get(&key).copied()) {
        return cached;
    }
    let count_f = count as f64;
    let factors: Vec<f64> = (0..=errors)
        .map(|k| log_gamma(count + 1) - log_gamma(k + 1) - log_gamma(count - k + 1))
        .collect();
    let (mut low, mut high) = (errors as f64 / count_f, 1.0);
    for _ in 0..70 {
        let middle = (low + high) / 2.0;
        if middle >= 1.0 {
            break;
        }
        let (log_p, log_one_minus_p) = (middle.ln(), (-middle).ln_1p());
        let terms: Vec<f64> = factors
            .iter()
            .enumerate()
            .map(|(k, c)| c + k as f64 * log_p + (count - k) as f64 * log_one_minus_p)
            .collect();
        let largest = terms.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let cdf = largest.exp() * compensated_sum(terms.iter().map(|t| (t - largest).exp()));
        if cdf > alpha {
            low = middle;
        } else {
            high = middle;
        }
    }
    let result = (low + high) / 2.0;
    BINOMIAL_CACHE.with_borrow_mut(|cache| {
        if cache.len() >= 32768 {
            cache.clear();
        }
        cache.insert(key, result);
    });
    result
}

pub(super) fn compensated_sum(values: impl IntoIterator<Item = f64>) -> f64 {
    // Neumaier summation matches the compensation used by Python's sum().
    let (mut sum, mut correction): (f64, f64) = (0.0, 0.0);
    for value in values {
        let next = sum + value;
        correction += if sum.abs() >= value.abs() {
            (sum - next) + value
        } else {
            (value - next) + sum
        };
        sum = next;
    }
    if correction != 0.0 && correction.is_finite() {
        sum + correction
    } else {
        sum
    }
}

// The reference macOS arm64 build of CPython contracts the native math
// expressions. The tested Debian build uses separate operations. The
// surrounding Python arithmetic always rounds each operation.
fn multiply_add(a: f64, b: f64, c: f64) -> f64 {
    if cfg!(all(target_vendor = "apple", target_arch = "aarch64")) {
        a.mul_add(b, c)
    } else {
        a * b + c
    }
}

fn polynomial(x: f64, coefficients: [f64; 8]) -> f64 {
    coefficients
        .into_iter()
        .reduce(|acc, c| multiply_add(acc, x, c))
        .unwrap()
}

#[allow(clippy::excessive_precision)]
fn inverse_normal(p: f64) -> f64 {
    // Wichura's AS241 rational approximations, used by statistics.NormalDist.
    let q = p - 0.5;
    if q.abs() <= 0.425 {
        let r = multiply_add(-q, q, 0.180625);
        let numerator = polynomial(
            r,
            [
                2.50908_09287_30122_6727e3,
                3.34305_75583_58812_8105e4,
                6.72657_70927_00870_0853e4,
                4.59219_53931_54987_1457e4,
                1.37316_93765_50946_1125e4,
                1.97159_09503_06551_4427e3,
                1.33141_66789_17843_7745e2,
                3.38713_28727_96366_6080,
            ],
        ) * q;
        let denominator = polynomial(
            r,
            [
                5.22649_52788_52854_5610e3,
                2.87290_85735_72194_2674e4,
                3.93078_95800_09271_0610e4,
                2.12137_94301_58659_5867e4,
                5.39419_60214_24751_1077e3,
                6.87187_00749_20579_0830e2,
                4.23133_30701_60091_1252e1,
                1.0,
            ],
        );
        return numerator / denominator;
    }
    let tail = if q <= 0.0 { p } else { 1.0 - p };
    let r = (-tail.ln()).sqrt();
    let (shift, num, den) = if r <= 5.0 {
        (
            1.6,
            [
                7.74545_01427_83414_07640e-4,
                2.27238_44989_26918_45833e-2,
                2.41780_72517_74506_11770e-1,
                1.27045_82524_52368_38258,
                3.64784_83247_63204_60504,
                5.76949_72214_60691_40550,
                4.63033_78461_56545_29590,
                1.42343_71107_49683_57734,
            ],
            [
                1.05075_00716_44416_84324e-9,
                5.47593_80849_95344_94600e-4,
                1.51986_66563_61645_71966e-2,
                1.48103_97642_74800_74590e-1,
                6.89767_33498_51000_04550e-1,
                1.67638_48301_83803_84940,
                2.05319_16266_37758_82187,
                1.0,
            ],
        )
    } else {
        (
            5.0,
            [
                2.01033_43992_92288_13265e-7,
                2.71155_55687_43487_57815e-5,
                1.24266_09473_88078_43860e-3,
                2.65321_89526_57612_30930e-2,
                2.96560_57182_85048_91230e-1,
                1.78482_65399_17291_33580,
                5.46378_49111_64114_36990,
                6.65790_46435_01103_77720,
            ],
            [
                2.04426_31033_89939_78564e-15,
                1.42151_17583_16445_88870e-7,
                1.84631_83175_10054_68180e-5,
                7.86869_13114_56132_59100e-4,
                1.48753_61290_85061_48525e-2,
                1.36929_88092_27358_05310e-1,
                5.99832_20655_58879_37690e-1,
                1.0,
            ],
        )
    };
    let x = polynomial(r - shift, num) / polynomial(r - shift, den);
    if q < 0.0 { -x } else { x }
}

pub(super) fn wilson_interval(successes: usize, count: usize, confidence: f64) -> [f64; 2] {
    if count == 0 {
        return [0.0, 1.0];
    }
    let count = count as f64;
    let z = inverse_normal((1.0 + confidence) / 2.0);
    let p = successes as f64 / count;
    let denominator = 1.0 + z * z / count;
    let center = (p + z * z / (2.0 * count)) / denominator;
    let radius = z * ((p * (1.0 - p) + z * z / (4.0 * count)) / count).sqrt() / denominator;
    [(center - radius).max(0.0), (center + radius).min(1.0)]
}

#[cfg(all(
    test,
    target_arch = "aarch64",
    any(target_os = "macos", all(target_os = "linux", target_env = "gnu"))
))]
mod tests {
    use super::wilson_interval;

    #[test]
    fn wilson_bound_matches_reference_math_on_arm64() {
        let upper = if cfg!(target_os = "macos") {
            0.48989083645459713
        } else {
            0.4898908364545972
        };
        assert_eq!(wilson_interval(0, 4, 0.95), [0.0, upper]);
    }
}

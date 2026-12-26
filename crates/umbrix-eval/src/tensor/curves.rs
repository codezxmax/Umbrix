//! `e^x` and its relatives for 32 bits, with nothing but sums, products and choices. Unlike
//! the ones of the system, the compiler can do several at once, and every machine gives
//! exactly the same numbers. They follow the Cephes library (Stephen L. Moshier).

/// Within 2 units in the last place.
#[inline(always)]
pub fn exp(x: f32) -> f32 {
    // Adding and subtracting it rounds to an integer, which stays in the low bits.
    const ROUND: f32 = 12_582_912.0;
    // Out of these limits the result is 0 or infinity anyway. NaN goes on as it is.
    let v = if x < -104.0 { -104.0 } else { x };
    let v = if v > 89.0 { 89.0 } else { v };
    let moved = v * std::f32::consts::LOG2_E + ROUND;
    let n = moved - ROUND;
    let whole = (moved.to_bits() as i32).wrapping_sub(ROUND.to_bits() as i32);
    // ln 2 in two parts, so that nothing is lost when subtracting it.
    let r = v - n * 0.693_359_4 - n * -2.121_944_4e-4;
    let mut p = 1.987_569_1e-4;
    p = p * r + 1.398_199_9e-3;
    p = p * r + 8.333_452e-3;
    p = p * r + 4.166_579_6e-2;
    p = p * r + 1.666_666_5e-1;
    p = p * r + 0.5;
    p = p * r * r + r + 1.0;
    // 2^n in two steps: by itself it may be out of range when the result is not.
    let half = whole >> 1;
    let power = |n: i32| f32::from_bits((n.wrapping_add(127) as u32) << 23);
    let y = p * power(half) * power(whole.wrapping_sub(half));
    if x > 88.722_84 {
        f32::INFINITY
    } else {
        y
    }
}

#[inline(always)]
pub fn tanh(x: f32) -> f32 {
    let size = x.abs();
    let z = x * x;
    let mut p = -5.704_988_7e-3;
    p = p * z + 2.063_909e-2;
    p = p * z - 5.373_971_5e-2;
    p = p * z + 1.333_144_2e-1;
    p = p * z - 3.333_328e-1;
    let near = p * z * x + x;
    let far = 1.0 - 2.0 / (exp(size + size) + 1.0);
    if size < 0.625 {
        near
    } else if x < 0.0 {
        -far
    } else {
        far
    }
}

/// Written so that a very negative number does not overflow.
#[inline(always)]
pub fn sigmoid(x: f32) -> f32 {
    let e = exp(-x.abs());
    let top = if x < 0.0 { e } else { 1.0 };
    top / (1.0 + e)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curves_are_as_exact_as_32_bits_allow() {
        let mut x = -110.0f32;
        while x < 95.0 {
            let (e, t, s) = (exp(x), tanh(x), sigmoid(x));
            let wide = x as f64;
            let close = |a: f32, b: f64, tolerance: f64| {
                let b32 = b as f32;
                a == b32 || (a as f64 - b).abs() <= b.abs() * tolerance + 1.5e-45
            };
            assert!(close(e, wide.exp(), 2.4e-7), "exp({x}) = {e}");
            assert!(close(t, wide.tanh(), 2.4e-7), "tanh({x}) = {t}");
            assert!(close(s, 1.0 / (1.0 + (-wide).exp()), 3.6e-7), "sigmoid({x}) = {s}");
            x += 0.003_7;
        }
        assert!(exp(f32::NAN).is_nan() && tanh(f32::NAN).is_nan() && sigmoid(f32::NAN).is_nan());
        assert_eq!((exp(f32::INFINITY), exp(f32::NEG_INFINITY), exp(0.0)), (f32::INFINITY, 0.0, 1.0));
        assert_eq!((tanh(f32::INFINITY), tanh(f32::NEG_INFINITY), tanh(-0.0)), (1.0, -1.0, 0.0));
        assert_eq!((sigmoid(f32::INFINITY), sigmoid(f32::NEG_INFINITY)), (1.0, 0.0));
    }
}

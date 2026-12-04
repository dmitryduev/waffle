//! The little numerics the simulator needs and would otherwise import: a seeded generator, a 2-D FFT
//! on top of rustfft, a Cholesky solve and a symmetric eigensolver for 120x120 matrices.

use rustfft::num_complex::Complex;
use rustfft::{Fft, FftPlanner};
use std::sync::Arc;

pub type C64 = Complex<f64>;

/// xoshiro256++ seeded through splitmix64: the same seed gives the same night.
#[derive(Clone)]
pub struct Rng([u64; 4]);

impl Rng {
    pub fn new(seed: u64) -> Self {
        let mut z = seed;
        Rng([0; 4].map(|_| {
            z = z.wrapping_add(0x9E3779B97F4A7C15);
            let mut x = z;
            x = (x ^ (x >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
            x = (x ^ (x >> 27)).wrapping_mul(0x94D049BB133111EB);
            x ^ (x >> 31)
        }))
    }
    pub fn next_u64(&mut self) -> u64 {
        let s = &mut self.0;
        let out = s[0].wrapping_add(s[3]).rotate_left(23).wrapping_add(s[0]);
        let t = s[1] << 17;
        s[2] ^= s[0];
        s[3] ^= s[1];
        s[1] ^= s[2];
        s[0] ^= s[3];
        s[2] ^= t;
        s[3] = s[3].rotate_left(45);
        out
    }
    /// Uniform in (0, 1].
    pub fn uniform(&mut self) -> f64 {
        ((self.next_u64() >> 11) + 1) as f64 / 9007199254740992.0
    }
    pub fn gauss(&mut self) -> f64 {
        (-2.0 * self.uniform().ln()).sqrt() * (std::f64::consts::TAU * self.uniform()).cos()
    }
    /// Poisson deviate. Always consumes two uniforms, whatever the mean, so that two runs with different
    /// knobs draw from aligned random streams and can be compared.
    /// Exact by inversion below a mean of 30, a rounded Gaussian above; a quad cell does not need the tails.
    pub fn poisson(&mut self, mean: f64) -> f64 {
        let (u, v) = (self.uniform(), self.uniform());
        if mean <= 0.0 {
            0.0
        } else if mean < 30.0 {
            let (mut k, mut p) = (0.0, (-mean).exp());
            let mut cdf = p;
            while cdf < u && k < 200.0 {
                k += 1.0;
                p *= mean / k;
                cdf += p;
            }
            k
        } else {
            (mean + mean.sqrt() * (-2.0 * u.ln()).sqrt() * (std::f64::consts::TAU * v).cos()).round().max(0.0)
        }
    }
}

/// erf to 1.5e-7 (Abramowitz and Stegun 7.1.26).
pub fn erf(x: f64) -> f64 {
    let t = 1.0 / (1.0 + 0.3275911 * x.abs());
    let poly = t * (0.254829592 + t * (-0.284496736 + t * (1.421413741 + t * (-1.453152027 + t * 1.061405429))));
    (1.0 - poly * (-x * x).exp()).copysign(x)
}

/// Unnormalised 2-D FFT of a square array, in place.
pub struct Fft2 {
    pub n: usize,
    fwd: Arc<dyn Fft<f64>>,
    inv: Arc<dyn Fft<f64>>,
    scratch: Vec<C64>,
}

impl Fft2 {
    pub fn new(n: usize) -> Self {
        let mut planner = FftPlanner::new();
        let (fwd, inv) = (planner.plan_fft_forward(n), planner.plan_fft_inverse(n));
        let scratch = vec![C64::default(); fwd.get_inplace_scratch_len().max(inv.get_inplace_scratch_len())];
        Fft2 { n, fwd, inv, scratch }
    }
    /// `rows_used`: rows below this index are known to be zero on input and are skipped in the first pass.
    pub fn run(&mut self, buf: &mut [C64], inverse: bool, rows_used: usize) {
        let n = self.n;
        let fft = if inverse { &self.inv } else { &self.fwd };
        fft.process_with_scratch(&mut buf[..rows_used * n], &mut self.scratch);
        transpose(buf, n);
        fft.process_with_scratch(buf, &mut self.scratch);
        transpose(buf, n);
    }
}

fn transpose(buf: &mut [C64], n: usize) {
    for j in 0..n {
        for i in j + 1..n {
            buf.swap(j * n + i, i * n + j);
        }
    }
}

/// Solve A X = B for a symmetric positive definite A (n x n, row-major, destroyed); B is n x m and becomes X.
pub fn cholesky_solve(a: &mut [f64], n: usize, b: &mut [f64], m: usize) {
    for j in 0..n {
        for k in 0..j {
            let ljk = a[j * n + k];
            for i in j..n {
                a[i * n + j] -= a[i * n + k] * ljk;
            }
        }
        let d = a[j * n + j].sqrt();
        assert!(d.is_finite() && d > 0.0, "matrix is not positive definite");
        for i in j..n {
            a[i * n + j] /= d;
        }
    }
    for i in 0..n {
        for k in 0..i {
            let l = a[i * n + k];
            let (head, tail) = b.split_at_mut(i * m);
            for c in 0..m {
                tail[c] -= l * head[k * m + c];
            }
        }
        let d = a[i * n + i];
        b[i * m..(i + 1) * m].iter_mut().for_each(|x| *x /= d);
    }
    for i in (0..n).rev() {
        for k in i + 1..n {
            let l = a[k * n + i];
            let (head, tail) = b.split_at_mut(k * m);
            for c in 0..m {
                head[i * m + c] -= l * tail[c];
            }
        }
        let d = a[i * n + i];
        b[i * m..(i + 1) * m].iter_mut().for_each(|x| *x /= d);
    }
}

/// Eigenvalues (descending) and eigenvectors (as columns, row-major n x n) of a symmetric matrix, by cyclic Jacobi.
pub fn sym_eigen(a: &[f64], n: usize) -> (Vec<f64>, Vec<f64>) {
    let mut a = a.to_vec();
    let mut v = vec![0.0; n * n];
    (0..n).for_each(|i| v[i * n + i] = 1.0);
    for _sweep in 0..100 {
        let off: f64 = (0..n).flat_map(|p| (p + 1..n).map(move |q| (p, q))).map(|(p, q)| a[p * n + q].powi(2)).sum();
        let diag: f64 = (0..n).map(|i| a[i * n + i].powi(2)).sum();
        if off <= 1e-26 * diag {
            break;
        }
        for p in 0..n - 1 {
            for q in p + 1..n {
                let apq = a[p * n + q];
                if apq == 0.0 {
                    continue;
                }
                let theta = (a[q * n + q] - a[p * n + p]) / (2.0 * apq);
                let t = theta.signum() / (theta.abs() + (theta * theta + 1.0).sqrt());
                let c = 1.0 / (t * t + 1.0).sqrt();
                let s = t * c;
                for k in 0..n {
                    let (x, y) = (a[k * n + p], a[k * n + q]);
                    (a[k * n + p], a[k * n + q]) = (c * x - s * y, s * x + c * y);
                }
                for k in 0..n {
                    let (x, y) = (a[p * n + k], a[q * n + k]);
                    (a[p * n + k], a[q * n + k]) = (c * x - s * y, s * x + c * y);
                }
                for k in 0..n {
                    let (x, y) = (v[k * n + p], v[k * n + q]);
                    (v[k * n + p], v[k * n + q]) = (c * x - s * y, s * x + c * y);
                }
            }
        }
    }
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&i, &j| a[j * n + j].total_cmp(&a[i * n + i]));
    let values = order.iter().map(|&i| a[i * n + i]).collect();
    let mut vectors = vec![0.0; n * n];
    for (col, &i) in order.iter().enumerate() {
        (0..n).for_each(|k| vectors[k * n + col] = v[k * n + i]);
    }
    (values, vectors)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cholesky_and_eigen_agree_with_a_known_matrix() {
        // A = [[4,1,2],[1,3,0],[2,0,5]]; eigenvalues sum to the trace, multiply to the determinant (43)
        let a = [4.0, 1.0, 2.0, 1.0, 3.0, 0.0, 2.0, 0.0, 5.0];
        let (vals, vecs) = sym_eigen(&a, 3);
        assert!((vals.iter().sum::<f64>() - 12.0).abs() < 1e-12);
        assert!((vals.iter().product::<f64>() - 43.0).abs() < 1e-10);
        for col in 0..3 {
            for row in 0..3 {
                let av: f64 = (0..3).map(|k| a[row * 3 + k] * vecs[k * 3 + col]).sum();
                assert!((av - vals[col] * vecs[row * 3 + col]).abs() < 1e-12);
            }
        }
        let mut b = [7.0, 4.0, 7.0]; // A * [1, 1, 1]
        cholesky_solve(&mut a.clone(), 3, &mut b, 1);
        assert!(b.iter().all(|x| (x - 1.0).abs() < 1e-12));
    }

    #[test]
    fn erf_and_fft_round_trip() {
        assert!((erf(0.5) - 0.5204998778).abs() < 2e-7 && (erf(-2.0) + 0.9953222650).abs() < 2e-7);
        let mut fft = Fft2::new(12);
        let mut rng = Rng::new(1);
        let orig: Vec<C64> = (0..144).map(|_| C64::new(rng.gauss(), rng.gauss())).collect();
        let mut buf = orig.clone();
        fft.run(&mut buf, false, 12);
        fft.run(&mut buf, true, 12);
        assert!(buf.iter().zip(&orig).all(|(a, b)| (a / 144.0 - b).norm() < 1e-12));
    }
}

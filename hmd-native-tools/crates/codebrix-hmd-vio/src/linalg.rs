//! The little dense linear algebra the filter needs: a row-major `f64`
//! matrix, Cholesky factorisation, triangular solves, Householder
//! compression of tall systems and Givens rotations, and chi-square
//! quantiles for outlier gating.
//!
//! Written for this crate (textbook methods: G. H. Golub and C. F. Van
//! Loan, "Matrix Computations"); the sizes involved do not justify a
//! linear algebra library: with the default settings the error state has
//! at most about 125 variables (16 core, 6 per clone for up to 12 clones:
//! the default 11 plus the one added before the oldest leaves, 3 per
//! landmark for up to 12 landmarks), and a stacked update has up to
//! a couple of thousand rows before [`qr_compress`] reduces it to at most
//! as many rows as it has columns.

use std::ops::{Index, IndexMut};

use glam::{DMat3, DVec3};

/// A dense matrix of `f64`, stored row by row.
#[derive(Debug, Clone, PartialEq)]
pub struct Mat {
    rows: usize,
    cols: usize,
    data: Vec<f64>,
}

impl Index<(usize, usize)> for Mat {
    type Output = f64;

    #[inline]
    fn index(&self, (r, c): (usize, usize)) -> &f64 {
        debug_assert!(r < self.rows && c < self.cols);
        &self.data[r * self.cols + c]
    }
}

impl IndexMut<(usize, usize)> for Mat {
    #[inline]
    fn index_mut(&mut self, (r, c): (usize, usize)) -> &mut f64 {
        debug_assert!(r < self.rows && c < self.cols);
        &mut self.data[r * self.cols + c]
    }
}

impl Mat {
    /// A matrix of zeros.
    pub fn zeros(rows: usize, cols: usize) -> Self {
        Self {
            rows,
            cols,
            data: vec![0.0; rows * cols],
        }
    }

    /// The `n` x `n` identity.
    pub fn identity(n: usize) -> Self {
        let mut m = Self::zeros(n, n);
        for i in 0..n {
            m[(i, i)] = 1.0;
        }
        m
    }

    /// A matrix from its rows.
    ///
    /// # Panics
    ///
    /// If the rows differ in length.
    pub fn from_rows(rows: &[&[f64]]) -> Self {
        let cols = rows.first().map_or(0, |r| r.len());
        let mut data = Vec::with_capacity(rows.len() * cols);
        for r in rows {
            assert_eq!(r.len(), cols, "rows of different lengths");
            data.extend_from_slice(r);
        }
        Self {
            rows: rows.len(),
            cols,
            data,
        }
    }

    /// Number of rows.
    #[inline]
    pub fn rows(&self) -> usize {
        self.rows
    }

    /// Number of columns.
    #[inline]
    pub fn cols(&self) -> usize {
        self.cols
    }

    /// Row `r`.
    #[inline]
    pub fn row(&self, r: usize) -> &[f64] {
        &self.data[r * self.cols..(r + 1) * self.cols]
    }

    /// Row `r`, for changes.
    #[inline]
    pub fn row_mut(&mut self, r: usize) -> &mut [f64] {
        &mut self.data[r * self.cols..(r + 1) * self.cols]
    }

    /// Two different rows, for changes.
    pub fn two_rows_mut(&mut self, a: usize, b: usize) -> (&mut [f64], &mut [f64]) {
        assert!(a != b);
        let c = self.cols;
        if a < b {
            let (top, bottom) = self.data.split_at_mut(b * c);
            (&mut top[a * c..(a + 1) * c], &mut bottom[..c])
        } else {
            let (top, bottom) = self.data.split_at_mut(a * c);
            let (rb, ra) = (&mut top[b * c..(b + 1) * c], &mut bottom[..c]);
            (ra, rb)
        }
    }

    /// The transpose.
    pub fn transpose(&self) -> Mat {
        let mut t = Mat::zeros(self.cols, self.rows);
        for r in 0..self.rows {
            for c in 0..self.cols {
                t.data[c * self.rows + r] = self.data[r * self.cols + c];
            }
        }
        t
    }

    /// `self * other`.
    pub fn mul(&self, other: &Mat) -> Mat {
        assert_eq!(self.cols, other.rows, "inner dimensions differ");
        let mut out = Mat::zeros(self.rows, other.cols);
        let n = other.cols;
        for i in 0..self.rows {
            let out_row = &mut out.data[i * n..(i + 1) * n];
            for (k, &a) in self.row(i).iter().enumerate() {
                if a == 0.0 {
                    continue;
                }
                let b_row = &other.data[k * n..(k + 1) * n];
                for (o, &b) in out_row.iter_mut().zip(b_row) {
                    *o += a * b;
                }
            }
        }
        out
    }

    /// `self * other^T`.
    pub fn mul_transpose(&self, other: &Mat) -> Mat {
        assert_eq!(self.cols, other.cols, "inner dimensions differ");
        let mut out = Mat::zeros(self.rows, other.rows);
        for i in 0..self.rows {
            let a = self.row(i);
            for j in 0..other.rows {
                out.data[i * other.rows + j] = dot(a, other.row(j));
            }
        }
        out
    }

    /// `self * v`.
    pub fn mul_vec(&self, v: &[f64]) -> Vec<f64> {
        assert_eq!(self.cols, v.len());
        (0..self.rows).map(|r| dot(self.row(r), v)).collect()
    }

    /// A copy of the block of `rows` x `cols` starting at (`r`, `c`).
    pub fn block(&self, r: usize, c: usize, rows: usize, cols: usize) -> Mat {
        let mut out = Mat::zeros(rows, cols);
        for i in 0..rows {
            out.row_mut(i).copy_from_slice(&self.row(r + i)[c..c + cols]);
        }
        out
    }

    /// Overwrites the block starting at (`r`, `c`) with `block`.
    pub fn set_block(&mut self, r: usize, c: usize, block: &Mat) {
        for i in 0..block.rows {
            self.row_mut(r + i)[c..c + block.cols].copy_from_slice(block.row(i));
        }
    }

    /// The 3 x 3 block at (`r`, `c`).
    pub fn get3(&self, r: usize, c: usize) -> DMat3 {
        DMat3::from_cols(
            DVec3::new(self[(r, c)], self[(r + 1, c)], self[(r + 2, c)]),
            DVec3::new(self[(r, c + 1)], self[(r + 1, c + 1)], self[(r + 2, c + 1)]),
            DVec3::new(self[(r, c + 2)], self[(r + 1, c + 2)], self[(r + 2, c + 2)]),
        )
    }

    /// Writes a 3 x 3 block at (`r`, `c`).
    pub fn set3(&mut self, r: usize, c: usize, m: &DMat3) {
        for i in 0..3 {
            for j in 0..3 {
                self[(r + i, c + j)] = m.col(j)[i];
            }
        }
    }

    /// Adds a 3 x 3 block at (`r`, `c`).
    pub fn add3(&mut self, r: usize, c: usize, m: &DMat3) {
        for i in 0..3 {
            for j in 0..3 {
                self[(r + i, c + j)] += m.col(j)[i];
            }
        }
    }

    /// Writes a 3-vector into row `r` starting at column `c`.
    pub fn set_row3(&mut self, r: usize, c: usize, v: DVec3) {
        self[(r, c)] = v.x;
        self[(r, c + 1)] = v.y;
        self[(r, c + 2)] = v.z;
    }

    /// Makes the matrix exactly symmetric (mean of it and its transpose).
    pub fn symmetrize(&mut self) {
        assert_eq!(self.rows, self.cols);
        for i in 0..self.rows {
            for j in i + 1..self.cols {
                let m = 0.5 * (self[(i, j)] + self[(j, i)]);
                self[(i, j)] = m;
                self[(j, i)] = m;
            }
        }
    }

    /// The diagonal.
    pub fn diagonal(&self) -> Vec<f64> {
        (0..self.rows.min(self.cols)).map(|i| self[(i, i)]).collect()
    }

    /// Lower-triangular `L` with `self = L L^T`; `None` if the matrix is not
    /// (numerically) positive definite.
    pub fn cholesky(&self) -> Option<Mat> {
        assert_eq!(self.rows, self.cols);
        let n = self.rows;
        let mut l = Mat::zeros(n, n);
        for j in 0..n {
            let lj = l.row(j)[..j].to_vec();
            let d = self[(j, j)] - dot(&lj, &lj);
            if d.is_nan() || d <= 0.0 || !d.is_finite() {
                return None;
            }
            let djj = d.sqrt();
            l[(j, j)] = djj;
            for i in j + 1..n {
                let s = self[(i, j)] - dot(&l.row(i)[..j], &lj);
                l[(i, j)] = s / djj;
            }
        }
        Some(l)
    }

    /// The square matrix with rows and columns `start..start + count`
    /// removed.
    pub fn remove_square(&self, start: usize, count: usize) -> Mat {
        assert_eq!(self.rows, self.cols);
        let n = self.rows;
        let keep: Vec<usize> = (0..n).filter(|&i| i < start || i >= start + count).collect();
        let m = keep.len();
        let mut out = Mat::zeros(m, m);
        for (oi, &i) in keep.iter().enumerate() {
            let row = self.row(i);
            let o = out.row_mut(oi);
            o[..start].copy_from_slice(&row[..start]);
            o[start..].copy_from_slice(&row[start + count..]);
        }
        out
    }

    /// The square matrix with `count` zero rows and columns inserted at
    /// `at`.
    pub fn insert_square(&self, at: usize, count: usize) -> Mat {
        assert_eq!(self.rows, self.cols);
        let n = self.rows;
        let m = n + count;
        let mut out = Mat::zeros(m, m);
        for i in 0..n {
            let oi = if i < at { i } else { i + count };
            let row = self.row(i);
            let o = out.row_mut(oi);
            o[..at].copy_from_slice(&row[..at]);
            o[at + count..].copy_from_slice(&row[at..]);
        }
        out
    }

    /// Largest absolute difference from another matrix of the same size.
    pub fn max_abs_diff(&self, other: &Mat) -> f64 {
        assert_eq!((self.rows, self.cols), (other.rows, other.cols));
        self.data
            .iter()
            .zip(&other.data)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f64::max)
    }
}

/// Dot product.
#[inline]
pub fn dot(a: &[f64], b: &[f64]) -> f64 {
    debug_assert_eq!(a.len(), b.len());
    // Four accumulators let the compiler vectorise.
    let mut s = [0.0f64; 4];
    let chunks = a.len() / 4;
    for i in 0..chunks {
        for k in 0..4 {
            s[k] += a[4 * i + k] * b[4 * i + k];
        }
    }
    let mut total = (s[0] + s[1]) + (s[2] + s[3]);
    for i in 4 * chunks..a.len() {
        total += a[i] * b[i];
    }
    total
}

/// Solves `L X = B` for `X` in place (`L` lower triangular, from
/// [`Mat::cholesky`]); `b` has `L.rows()` rows.
pub fn solve_lower_in_place(l: &Mat, b: &mut Mat) {
    let n = l.rows();
    assert_eq!(b.rows(), n);
    for i in 0..n {
        let lii = l[(i, i)];
        for k in 0..i {
            let lik = l[(i, k)];
            if lik == 0.0 {
                continue;
            }
            let (bi, bk) = b.two_rows_mut(i, k);
            for (x, y) in bi.iter_mut().zip(bk.iter()) {
                *x -= lik * y;
            }
        }
        for x in b.row_mut(i) {
            *x /= lii;
        }
    }
}

/// Solves `L x = b` in place (`L` lower triangular).
pub fn solve_lower_vec(l: &Mat, b: &mut [f64]) {
    let n = l.rows();
    assert_eq!(b.len(), n);
    for i in 0..n {
        let s = b[i] - dot(&l.row(i)[..i], &b[..i]);
        b[i] = s / l[(i, i)];
    }
}

/// Solves `L^T x = b` in place (`L` lower triangular).
pub fn solve_upper_transposed_vec(l: &Mat, b: &mut [f64]) {
    let n = l.rows();
    assert_eq!(b.len(), n);
    for i in (0..n).rev() {
        let mut s = b[i];
        for k in i + 1..n {
            s -= l[(k, i)] * b[k];
        }
        b[i] = s / l[(i, i)];
    }
}

/// A Givens rotation `(c, s)` with `[c s; -s c] [a; b] = [r; 0]`.
#[inline]
pub fn givens(a: f64, b: f64) -> (f64, f64) {
    if b == 0.0 {
        (1.0, 0.0)
    } else if b.abs() > a.abs() {
        let t = a / b;
        let s = 1.0 / (1.0 + t * t).sqrt();
        (s * t, s)
    } else {
        let t = b / a;
        let c = 1.0 / (1.0 + t * t).sqrt();
        (c, c * t)
    }
}

/// Applies a Givens rotation to two rows: `x' = c x + s y`, `y' = -s x + c y`.
#[inline]
pub fn rotate_rows(x: &mut [f64], y: &mut [f64], c: f64, s: f64) {
    for (a, b) in x.iter_mut().zip(y.iter_mut()) {
        let (u, v) = (*a, *b);
        *a = c * u + s * v;
        *b = -s * u + c * v;
    }
}

/// Projects the linear system `r = Hx dx + Hf df + n` (with white noise of
/// unit variance) onto the left null space of `Hf`, eliminating `df`:
/// Givens rotations make `Hf` upper triangular; afterwards rows
/// `hf.cols()..` of `hx` and `r` are the projected system (white noise
/// again, because the rotations are orthonormal), and the first
/// `hf.cols()` rows describe `df`.
pub fn nullspace_project(hf: &mut Mat, hx: &mut Mat, r: &mut [f64]) {
    let m = hf.rows();
    assert_eq!(hx.rows(), m);
    assert_eq!(r.len(), m);
    for col in 0..hf.cols() {
        for row in (col + 1..m).rev() {
            let (c, s) = givens(hf[(row - 1, col)], hf[(row, col)]);
            if s == 0.0 {
                continue;
            }
            let (a, b) = hf.two_rows_mut(row - 1, row);
            rotate_rows(&mut a[col..], &mut b[col..], c, s);
            b[col] = 0.0;
            let (a, b) = hx.two_rows_mut(row - 1, row);
            rotate_rows(a, b, c, s);
            let (u, v) = (r[row - 1], r[row]);
            r[row - 1] = c * u + s * v;
            r[row] = -s * u + c * v;
        }
    }
}

/// Compresses a tall system `r = H dx + n` (unit white noise) to at most
/// `H.cols()` rows with a Householder QR factorisation: returns `(R, Q^T
/// r)` truncated to their first `H.cols()` rows (the rows below have zero
/// Jacobian, so they carry no information about `dx`). Systems no taller
/// than wide are returned unchanged.
pub fn qr_compress(mut h: Mat, mut r: Vec<f64>) -> (Mat, Vec<f64>) {
    let (m, n) = (h.rows(), h.cols());
    if m <= n {
        return (h, r);
    }
    let mut w = vec![0.0; n];
    let mut v = vec![0.0; m];
    for j in 0..n {
        // Householder vector for column j, rows j..m.
        let mut norm2 = 0.0;
        for i in j..m {
            norm2 += h[(i, j)] * h[(i, j)];
        }
        let norm = norm2.sqrt();
        if norm == 0.0 {
            continue;
        }
        let x0 = h[(j, j)];
        let alpha = if x0 > 0.0 { -norm } else { norm };
        for i in j..m {
            v[i] = h[(i, j)];
        }
        v[j] -= alpha;
        let vv = norm2 - x0 * x0 + (x0 - alpha) * (x0 - alpha);
        if vv <= 0.0 {
            continue;
        }
        let beta = 2.0 / vv;
        // w = v^T H (columns j..n), row by row for locality.
        w[j..].fill(0.0);
        let mut vr = 0.0;
        for i in j..m {
            let vi = v[i];
            if vi == 0.0 {
                continue;
            }
            let row = &h.row(i)[j..];
            for (wk, hk) in w[j..].iter_mut().zip(row) {
                *wk += vi * hk;
            }
            vr += vi * r[i];
        }
        for i in j..m {
            let f = beta * v[i];
            if f == 0.0 {
                continue;
            }
            let row = &mut h.row_mut(i)[j..];
            for (hk, wk) in row.iter_mut().zip(&w[j..]) {
                *hk -= f * wk;
            }
            r[i] -= f * vr;
        }
        for i in j + 1..m {
            h[(i, j)] = 0.0;
        }
    }
    let k = n.min(m);
    let out = h.block(0, 0, k, n);
    r.truncate(k);
    (out, r)
}

/// The `p` quantile (0.95 or 0.99; other values use the nearest of the
/// two) of the chi-square distribution with `dof` degrees of freedom:
/// exact for one and two degrees, Wilson and Hilferty's approximation
/// (within about 1 %) above.
pub fn chi_square_quantile(dof: usize, p: f64) -> f64 {
    let high = p >= 0.97;
    match dof {
        0 => 0.0,
        1 => {
            if high {
                6.6349
            } else {
                3.8415
            }
        }
        2 => {
            if high {
                9.2103
            } else {
                5.9915
            }
        }
        k => {
            let z = if high { 2.326_348 } else { 1.644_854 };
            let k = k as f64;
            let a = 2.0 / (9.0 * k);
            k * (1.0 - a + z * a.sqrt()).powi(3)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pseudo(seed: u64, rows: usize, cols: usize) -> Mat {
        let mut m = Mat::zeros(rows, cols);
        let mut s = seed;
        for r in 0..rows {
            for c in 0..cols {
                s = s.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                m[(r, c)] = ((s >> 11) as f64 / (1u64 << 53) as f64) * 2.0 - 1.0;
            }
        }
        m
    }

    #[test]
    fn products_and_transposes_agree() {
        let a = pseudo(1, 7, 5);
        let b = pseudo(2, 5, 4);
        let ab = a.mul(&b);
        let bt = b.transpose();
        assert!(a.mul_transpose(&bt).max_abs_diff(&ab) < 1e-12);
        let v = vec![0.5, -1.0, 2.0, 0.25];
        let bv = b.mul_vec(&v);
        let abv = a.mul_vec(&bv);
        assert!(abv.iter().zip(ab.mul_vec(&v)).all(|(x, y)| (x - y).abs() < 1e-12));
    }

    #[test]
    fn cholesky_solves_a_positive_definite_system() {
        let a = pseudo(4, 6, 6);
        let mut spd = a.mul_transpose(&a);
        for i in 0..6 {
            spd[(i, i)] += 0.5;
        }
        let l = spd.cholesky().unwrap();
        assert!(l.mul_transpose(&l).max_abs_diff(&spd) < 1e-12);
        let b = vec![1.0, -2.0, 0.5, 3.0, 0.0, 1.5];
        let mut x = b.clone();
        solve_lower_vec(&l, &mut x);
        solve_upper_transposed_vec(&l, &mut x);
        let back = spd.mul_vec(&x);
        assert!(back.iter().zip(&b).all(|(p, q)| (p - q).abs() < 1e-10));
        let mut bm = pseudo(5, 6, 3);
        let original = bm.clone();
        solve_lower_in_place(&l, &mut bm);
        assert!(l.mul(&bm).max_abs_diff(&original) < 1e-12);
        let mut not_pd = spd.clone();
        not_pd[(2, 2)] = -1.0;
        assert!(not_pd.cholesky().is_none());
    }

    #[test]
    fn insert_and_remove_are_inverse() {
        let a = pseudo(6, 5, 5);
        let grown = a.insert_square(2, 3);
        assert_eq!(grown.rows(), 8);
        assert_eq!(grown[(2, 2)], 0.0);
        assert_eq!(grown[(5, 6)], a[(2, 3)]);
        assert!(grown.remove_square(2, 3).max_abs_diff(&a) < 1e-15);
    }

    #[test]
    fn nullspace_projection_eliminates_the_feature() {
        let mut hf = pseudo(7, 8, 3);
        let mut hx = pseudo(8, 8, 4);
        let df = [0.3, -0.2, 0.9];
        let dx = [1.0, 2.0, -1.0, 0.5];
        // r = Hx dx + Hf df exactly.
        let mut r: Vec<f64> = (0..8)
            .map(|i| dot(hx.row(i), &dx) + dot(hf.row(i), &df))
            .collect();
        let hx0 = hx.clone();
        nullspace_project(&mut hf, &mut hx, &mut r);
        for (i, ri) in r.iter().enumerate().skip(3) {
            assert!(hf.row(i).iter().all(|v| v.abs() < 1e-12));
            // The projected rows no longer depend on df.
            assert!((ri - dot(hx.row(i), &dx)).abs() < 1e-12);
        }
        // Rotations keep the Gram matrix of Hx.
        assert!(hx.transpose().mul(&hx).max_abs_diff(&hx0.transpose().mul(&hx0)) < 1e-12);
    }

    #[test]
    fn qr_compression_keeps_the_information() {
        let h = pseudo(9, 20, 5);
        let r: Vec<f64> = (0..20).map(|i| (i as f64 * 0.37).sin()).collect();
        let (hc, rc) = qr_compress(h.clone(), r.clone());
        assert_eq!((hc.rows(), rc.len()), (5, 5));
        // Same normal equations: H^T H and H^T r.
        assert!(hc.transpose().mul(&hc).max_abs_diff(&h.transpose().mul(&h)) < 1e-10);
        let htr = h.transpose().mul_vec(&r);
        let htr_c = hc.transpose().mul_vec(&rc);
        assert!(htr.iter().zip(&htr_c).all(|(a, b)| (a - b).abs() < 1e-10));
        for i in 0..5 {
            for j in 0..i {
                assert!(hc[(i, j)].abs() < 1e-12, "upper triangular");
            }
        }
    }

    #[test]
    fn chi_square_quantiles_are_close_to_tables() {
        // Reference values from standard tables.
        for (dof, p95, p99) in [(3, 7.815, 11.345), (10, 18.307, 23.209), (30, 43.773, 50.892), (100, 124.342, 135.807)] {
            let a = chi_square_quantile(dof, 0.95);
            let b = chi_square_quantile(dof, 0.99);
            assert!((a / p95 - 1.0).abs() < 0.01, "{dof}: {a} vs {p95}");
            assert!((b / p99 - 1.0).abs() < 0.015, "{dof}: {b} vs {p99}");
        }
        assert_eq!(chi_square_quantile(1, 0.95), 3.8415);
    }
}

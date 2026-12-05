// Ported from Monado (https://gitlab.freedesktop.org/monado/monado), commit
// af5f17c441edfd145ceabe02d36177ecdf19de5f, files in
// src/xrt/tracking/constellation/lambdatwist/: lambdatwist_p3p.h, cubic.h,
// eig3x3known0.h, refine_lambda.h, quadratic.h (and mat.h, vec.h):
// Copyright 2019, Philipp Zabel; Copyright 2026, Beyley Cardellio.
// Licensed under the Boost Software License 1.0 (BSL-1.0); see
// THIRD-PARTY-NOTICES.txt in the workspace root.

//! The perspective-three-point (P3P) problem: the pose of a rigid object
//! from the directions in which a calibrated camera sees three of its
//! points, solved by Lambda Twist (M. Persson and K. Nordberg, "Lambda
//! Twist: An Accurate Fast Robust Perspective Three Point (P3P) Solver",
//! ECCV 2018).
//!
//! Given three unit bearings `yᵢ` in the camera frame and the three points
//! `xᵢ` in the model frame, the unknowns are the depths `λᵢ > 0` along the
//! bearings and the camera-from-model pose `(R, t)` with
//! `λᵢ yᵢ = R xᵢ + t`. Rigidity gives three quadratic equations in the
//! depths, `|λᵢ yᵢ - λⱼ yⱼ|² = |xᵢ - xⱼ|²`. Lambda Twist combines two of them
//! into a degenerate conic by one real root of a cubic, splits that conic
//! into two lines with an eigen decomposition of a symmetric 3x3 matrix
//! whose third eigenvalue is known to be zero, intersects each line with the
//! remaining conic (a quadratic), refines the depths by a few Gauss-Newton
//! steps on the three equations and builds `R` and `t` from them. There are
//! at most four solutions.
//!
//! # Conventions
//!
//! The solver is free of a camera convention: a bearing is the direction
//! from the camera centre towards the point, and a solution is kept only if
//! every point lies in front along its bearing (`λᵢ > 0`). For this crate's
//! cameras, which look down -Z, bearings of points in view have negative Z;
//! the tests use that convention.
//!
//! Its one caller is the deep search's [`crate::search::p3p_hypotheses`]: three blobs
//! of one camera (their rays from [`crate::rig::ViewCamera::unproject`]) against three
//! neighbouring LEDs of the model, every solution then checked against the motion
//! sensor's tilt and a fourth LED.

use std::ops::Deref;

use glam::{DMat3, DQuat, DVec3};

use crate::geometry::Isometry;

/// The most solutions [`p3p`] returns.
pub const MAX_SOLUTIONS: usize = 4;

/// One pose that explains the three observations of [`p3p`].
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct P3pSolution {
    /// The camera-from-model rotation `R`: `x_cam = R * x_model + t`.
    ///
    /// Built as in the paper (`R = Y X⁻¹` from the three points and their
    /// placed images) and not re-orthonormalised; it is a rotation to
    /// rounding, because the refined depths keep the three distances
    /// between the points (see [`P3pSolution::rotation_quat`]).
    pub rotation: DMat3,
    /// The camera-from-model translation `t`, in the units of the points.
    pub translation: DVec3,
    /// The depths `λᵢ > 0`: the distances from the camera centre to the
    /// points along their bearings, so that
    /// `rotation * points[i] + translation = depths[i] * rays[i].normalize()`.
    pub depths: [f64; 3],
}

impl P3pSolution {
    /// The rotation as a unit quaternion (normalised after the conversion,
    /// which absorbs the rounding in [`P3pSolution::rotation`]).
    pub fn rotation_quat(&self) -> DQuat {
        DQuat::from_mat3(&self.rotation).normalize()
    }

    /// The solution as the transform `camera_from_model`.
    pub fn camera_from_model(&self) -> Isometry {
        Isometry::new(self.rotation_quat(), self.translation)
    }
}

/// The solutions of [`p3p`]: up to [`MAX_SOLUTIONS`] of them, kept inline
/// (no allocation); use it as a slice of [`P3pSolution`].
#[derive(Debug, Clone, Copy, Default)]
pub struct P3pSolutions {
    solutions: [P3pSolution; MAX_SOLUTIONS],
    len: usize,
}

impl P3pSolutions {
    /// The solutions as a slice.
    pub fn as_slice(&self) -> &[P3pSolution] {
        &self.solutions[..self.len]
    }

    fn push(&mut self, solution: P3pSolution) {
        self.solutions[self.len] = solution;
        self.len += 1;
    }
}

impl Deref for P3pSolutions {
    type Target = [P3pSolution];

    fn deref(&self) -> &[P3pSolution] {
        self.as_slice()
    }
}

impl<'a> IntoIterator for &'a P3pSolutions {
    type Item = &'a P3pSolution;
    type IntoIter = std::slice::Iter<'a, P3pSolution>;

    fn into_iter(self) -> Self::IntoIter {
        self.as_slice().iter()
    }
}

/// Solves the perspective-three-point problem by Lambda Twist.
///
/// `rays[i]` is the bearing (direction from the camera centre, camera
/// frame) in which `points[i]` (model frame) is seen; bearings of any
/// non-zero length are accepted and normalised here. Returns the poses
/// `(R, t)`, `x_cam = R * x_model + t`, for which every `R * points[i] + t`
/// lies on its bearing at a positive depth: up to four, in the order the
/// algorithm finds them, none if the configuration is degenerate (for
/// example collinear points or parallel bearings). Solutions with a
/// non-finite value or a depth that is not positive after the refinement
/// are dropped.
///
/// The three points should be distinct and not collinear. Near the "danger
/// cylinder" (the camera centre on the cylinder through the three points
/// perpendicular to their plane) two solutions meet and lose accuracy, as
/// for every P3P solver.
pub fn p3p(rays: [DVec3; 3], points: [DVec3; 3]) -> P3pSolutions {
    let mut out = P3pSolutions::default();

    // 3: Normalize yᵢ.
    let [y1, y2, y3] = rays.map(normalise);
    let [x1, x2, x3] = points;

    // 4: Compute aᵢⱼ and bᵢⱼ according to (3).
    // Reusable intermediate values: Δxᵢⱼ = xᵢ - xⱼ.
    let dx12 = sub(x1, x2);
    let dx13 = sub(x1, x3);
    let dx23 = sub(x2, x3);

    // aᵢⱼ = |xᵢ - xⱼ|² (2)
    let a12 = dot(dx12, dx12);
    let a13 = dot(dx13, dx13);
    let a23 = dot(dx23, dx23);

    // bᵢⱼ = yᵢ^T yⱼ (3)
    let b12 = dot(y1, y2);
    let b13 = dot(y1, y3);
    let b23 = dot(y2, y3);

    // 5: Construct D₁ and D₂ from (5) and (6):
    //
    //   D₁ = M₁₂a₂₃ - M₂₃a₁₂,  D₂ = M₁₃a₂₃ - M₂₃a₁₃
    //
    // with
    //
    //         ⎛ 1  -b₁₂ 0 ⎞        ⎛ 1   0 -b₁₃⎞        ⎛ 0   0   0 ⎞
    //   M₁₂ = ⎜-b₁₂ 1   0 ⎟, M₁₃ = ⎜ 0   0   0 ⎟, M₂₃ = ⎜ 0   1 -b₂₃⎟
    //         ⎝ 0   0   0 ⎠        ⎝-b₁₃ 0   1 ⎠        ⎝ 0 -b₂₃  1 ⎠
    //
    // 6: Compute a real root γ of the cubic det(D₁ + γD₂) = 0 (8)-(10),
    // c₃γ³ + c₂γ² + c₁γ + c₀ = 0 (9) with c₃ = det(D₂) and c₀ = det(D₁)
    // (as the source says); the coefficients below are the expanded
    // determinant divided by the common factor a₂₃ (det(D₂) = a₂₃c₃,
    // det(D₁) = a₂₃c₀), which leaves the roots unchanged.
    let a23b123 = 2.0 * a23 * (b12 * b13 * b23 - 1.0);
    let s12_sq = 1.0 - b12 * b12;
    let s13_sq = 1.0 - b13 * b13;
    let s23_sq = 1.0 - b23 * b23;

    let c3 = a13 * (a13 * s23_sq - a23 * s13_sq);
    let c2 = a23 * (a23 - a12) * s13_sq + a13 * (a23b123 + (2.0 * a12 + a13) * s23_sq);
    let c1 = a23 * (a23 - a13) * s12_sq + a12 * (a23b123 + (2.0 * a13 + a12) * s23_sq);
    let c0 = a12 * (a12 * s23_sq - a23 * s12_sq);

    // The reduced cubic γ³ + (c₂/c₃)γ² + (c₁/c₃)γ + c₀/c₃. (The source says
    // "since det(D₂) > 0"; c₃ may have either sign, which does not change
    // the roots. A zero c₃ gives non-finite values and no solutions.)
    let gamma = reduced_cubic_real_root(c2 / c3, c1 / c3, c0 / c3);

    // 7: D₀ = D₁ + γD₂
    //
    //     ⎛ a₂₃ + γa₂₃  -a₂₃b₁₂            -γa₂₃b₁₃           ⎞
    //   = ⎜-a₂₃b₁₂       a₂₃ - a₁₂ - γa₁₃   a₁₂b₂₃ + γa₁₃b₂₃  ⎟
    //     ⎝-γa₂₃b₁₃      a₁₂b₂₃ + γa₁₃b₂₃  -a₁₂ + γ(a₂₃ - a₁₃)⎠
    //
    // D₀ is symmetric; only its upper triangle is used.
    let d0 = [
        a23 + gamma * a23,
        -a23 * b12,
        -gamma * a23 * b13,
        a23 - a12 - gamma * a13,
        (a12 + gamma * a13) * b23,
        -a12 + gamma * (a23 - a13),
    ];

    // 8: [E, σ₁, σ₂] = EIG3X3KNOWN0(D₀).
    let (e, sigma) = eig3x3known0(d0);

    // 9: s = ±√(-σ₂ / σ₁)
    let v = (-sigma[1] / sigma[0]).sqrt();

    // 10: Compute the τₖ > 0 for each s using Eqn (14) with the coefficients
    // of Eqn (15); 11: Λₖ by Eqn (16), λ₃ₖ = τₖλ₂ₖ, and Eqn (13), λ₁ₖ > 0.
    let mut lambdas = [[0.0f64; 3]; MAX_SOLUTIONS];
    let mut count = 0;
    for s in [v, -v] {
        let tmp = 1.0 / (s * e[1] - e[0]);
        let w0 = (e[3] - s * e[4]) * tmp; // ω₀ = (e₃ - se₄) / (se₁ - e₀)
        let w1 = (e[6] - s * e[7]) * tmp; // ω₁ = (e₆ - se₇) / (se₁ - e₀)

        // a = (a₁₃ - a₁₂)ω₁² + 2a₁₂b₁₃ω₁ - a₁₂
        // b = 2a₁₂b₁₃ω₀ - 2a₁₃b₁₂ω₁ - 2ω₀ω₁(a₁₂ - a₁₃)   (15)
        // c = a₁₃ + (a₁₃ - a₁₂)ω₀² - 2a₁₃b₁₂ω₀
        //           ^ this parenthesis was misplaced in the paper
        let a = (a13 - a12) * w1 * w1 + 2.0 * a12 * b13 * w1 - a12;
        let b = -2.0 * (a13 * b12 * w1 - a12 * b13 * w0 + w0 * w1 * (a12 - a13));
        let c = a13 + (a13 - a12) * w0 * w0 - 2.0 * a13 * b12 * w0;

        // The real roots τ₁, τ₂ of aτ² + bτ + c = 0.
        let Some((tau1, tau2)) = quadratic_real_roots(a, b, c) else {
            continue;
        };
        for tau in [tau1, tau2] {
            if tau > 0.0 {
                // The solution of equation (16) for λ₂ₖ is
                // λ₂ₖ = √(a₂₃ / (τₖ(-2b₂₃ + τₖ) + 1))
                //                   ^^ missing in the paper
                let tmp = tau * (-2.0 * b23 + tau) + 1.0;
                let l2 = (a23 / tmp).sqrt();
                // λ₃ₖ = τₖλ₂ₖ
                let l3 = tau * l2;
                // λ₁ₖ = ω₀λ₂ₖ + ω₁λ₃ₖ (13)
                let l1 = w0 * l2 + w1 * l3;
                if l1 > 0.0 {
                    lambdas[count] = [l1, l2, l3];
                    count += 1;
                }
            }
        }
    }

    // 12: X⁻¹ = (MIX(x₁ - x₂, x₁ - x₃))⁻¹
    let x_inv = mat3_invert(mix(dx12, dx13));

    // 13: for each valid Λₖ:
    for lambda in &mut lambdas[..count] {
        // 14: Gauss-Newton-Refine(Λₖ), see Section 3.8.
        gauss_newton_refine_lambda(lambda, a12, a13, a23, b12, b13, b23);

        let [l1, l2, l3] = *lambda;
        let l1y1 = scale(l1, y1); // λ₁ₖ y₁
        let dly12 = sub(l1y1, scale(l2, y2));
        let dly13 = sub(l1y1, scale(l3, y3));

        // 15: Yₖ = MIX(λ₁ₖ y₁ - λ₂ₖ y₂, λ₁ₖ y₁ - λ₃ₖ y₃)
        let y = mix(dly12, dly13);

        // 16: Rₖ = Yₖ X⁻¹
        let r = mat3_mul(&y, &x_inv);

        // 17: tₖ = λ₁ₖ y₁ - Rₖ x₁
        let t = sub(l1y1, mat3_vec3_mul(&r, x1));

        // Added here: drop what is not finite or not in front after the
        // refinement.
        let finite = r.iter().all(|v| v.is_finite()) && t.is_finite();
        if !finite || !lambda.iter().all(|&l| l > 0.0 && l.is_finite()) {
            continue;
        }

        // Row-major to glam's column-major.
        let rotation = DMat3::from_cols_array(&r).transpose();
        out.push(P3pSolution { rotation, translation: t, depths: *lambda });
    }

    // 18: Return all Rₖ, tₖ.
    out
}

/// The most Newton-Raphson steps of [`reduced_cubic_real_root`] (it takes
/// one more than this, as the source's `do … while (i-- > 0)` does).
const CUBIC_MAX_ITERS: usize = 100;

/// The stopping threshold of [`reduced_cubic_real_root`], on both `|f(x)|`
/// and the step.
const CUBIC_ROOT_EPSILON: f64 = 1e-10;

/// One real root of the reduced cubic `f(x) = x³ + bx² + cx + d`
/// (cubic.h), preferably one with a large derivative.
///
/// The derivative `f'(x) = 3x² + 2bx + c` has its critical points at
/// `x = (-b ± √(b² - 3c)) / 3`. If `b² ≤ 3c` the cubic is monotonic with a
/// single root, and Newton-Raphson starts at `-b/3` (the mean of the
/// roots). Otherwise the left critical point is a maximum and the right one
/// a minimum: if `f` is positive at the maximum, a root lies to its left
/// and the iteration starts a quarter of the half distance between the
/// critical points left of it; else it starts as far right of the minimum.
fn reduced_cubic_real_root(b: f64, c: f64, d: f64) -> f64 {
    let t1 = b * b;
    let t2 = 3.0 * c;
    let t3 = -b / 3.0;

    let mut r0 = if t1 <= t2 {
        t3
    } else {
        let t4 = (t1 - t2).sqrt() / 3.0;
        let cl = t3 - t4;
        let fx = cl * (cl * (cl + b) + c) + d;
        if fx > 0.0 {
            cl - t4 / 4.0
        } else {
            let cr = t3 + t4;
            cr + t4 / 4.0
        }
    };

    // Newton-Raphson: r0 = r0 - f(r0)/f'(r0).
    for _ in 0..=CUBIC_MAX_ITERS {
        let fx = r0 * (r0 * (r0 + b) + c) + d;
        let dx = fx / (r0 * (3.0 * r0 + 2.0 * b) + c);

        // Converged, or the step is so small that we come no closer.
        if fx.abs() < CUBIC_ROOT_EPSILON || dx.abs() < CUBIC_ROOT_EPSILON {
            return r0;
        }

        r0 -= dx;
    }

    r0
}

/// The real roots of the reduced quadratic `x² + bx + c = 0`, the larger
/// first; `None` if they are complex (quadratic.h).
fn reduced_quadratic_real_roots(b: f64, c: f64) -> Option<(f64, f64)> {
    let half_b = 0.5 * b;
    let quarter_v = half_b * half_b - c;

    if quarter_v < 0.0 {
        return None;
    }

    let half_y = quarter_v.sqrt();
    Some((-half_b + half_y, -half_b - half_y))
}

/// The real roots of `ax² + bx + c = 0`; `None` if they are complex
/// (quadratic.h).
fn quadratic_real_roots(a: f64, b: f64, c: f64) -> Option<(f64, f64)> {
    let a_inv = 1.0 / a;
    reduced_quadratic_real_roots(b * a_inv, c * a_inv)
}

/// Algorithm 2 of the paper, EIG3X3KNOWN0 (eig3x3known0.h): the eigen
/// decomposition of a symmetric 3x3 matrix `M` with a known zero
/// eigenvalue, given as its upper triangle `[m₁, m₂, m₃, m₅, m₆, m₉]`.
///
/// Returns the row-major eigenvector matrix `E` (columns 0 and 1 are the
/// unit eigenvectors of `σ[0]` and `σ[1]`; column 2, the eigenvector of the
/// zero eigenvalue, is not computed and left zero) and the two other
/// eigenvalues `σ`, the one of larger magnitude first.
fn eig3x3known0(m: [f64; 6]) -> ([f64; 9], [f64; 2]) {
    // 8, 9: b₃ = M(:,2) x M(:,3) normalised: skipped (not needed).
    let [m1, m2, m3, m5, m6, m9] = m;

    let m2_sq = m2 * m2;
    let m1_plus_m5 = m1 + m5;

    // 11: p₁ = -m₁ - m₅ - m₉ (the paper has +m₁)
    let p1 = -m1_plus_m5 - m9;

    // 12: p₀ = -m₂² - m₃² - m₆² + m₁m₅ + m₁m₉ + m₅m₉ (the paper has m₉ for m₁m₉)
    let p0 = -m2_sq - m3 * m3 - m6 * m6 + m1 * (m5 + m9) + m5 * m9;

    // 13: [σ₁, σ₂] as the roots of σ² + p₁σ + p₀ = 0. (Real for a symmetric
    // matrix; both stay zero if rounding makes the discriminant negative,
    // as in the source.)
    let (sigma1, sigma2) = reduced_quadratic_real_roots(p1, p0).unwrap_or((0.0, 0.0));

    // 16-19: the eigenvalue of larger magnitude first.
    let sigma = if sigma1.abs() > sigma2.abs() { [sigma1, sigma2] } else { [sigma2, sigma1] };
    let [r1, r2] = sigma;

    let m1m5_minus_m2sq = m1 * m5 - m2_sq;
    let m2m6_minus_m3m5 = m2 * m6 - m3 * m5;
    let m2m3_minus_m1m6 = m2 * m3 - m1 * m6;

    // 1: GETEIGVECTOR(m, r), open coded for both eigenvalues.
    // 2: c = r² + m₁m₅ - r(m₁ + m₅) - m₂²
    let tmp1 = 1.0 / (r1 * (r1 - m1_plus_m5) + m1m5_minus_m2sq);
    let tmp2 = 1.0 / (r2 * (r2 - m1_plus_m5) + m1m5_minus_m2sq);
    // 3: a₁ = (rm₃ + m₂m₆ - m₃m₅) / c
    // 4: a₂ = (rm₆ + m₂m₃ - m₁m₆) / c
    let a11 = (r1 * m3 + m2m6_minus_m3m5) * tmp1;
    let a12 = (r1 * m6 + m2m3_minus_m1m6) * tmp1;
    let a21 = (r2 * m3 + m2m6_minus_m3m5) * tmp2;
    let a22 = (r2 * m6 + m2m3_minus_m1m6) * tmp2;
    // 5: v = (a₁ a₂ 1); 6: return v / |v|
    let rnorm1 = 1.0 / (a11 * a11 + a12 * a12 + 1.0).sqrt();
    let rnorm2 = 1.0 / (a21 * a21 + a22 * a22 + 1.0).sqrt();

    let e = [
        a11 * rnorm1, a21 * rnorm2, 0.0, //
        a12 * rnorm1, a22 * rnorm2, 0.0, //
        rnorm1, rnorm2, 0.0,
    ];
    (e, sigma)
}

/// Gauss-Newton steps of [`gauss_newton_refine_lambda`] (chosen in the
/// source to match the precision of the original Lambda Twist).
const REFINE_LAMBDA_ITERATIONS: usize = 5;

/// Refines the depths `Λ = (λ₁, λ₂, λ₃)` by Gauss-Newton on the sum of
/// squares of equation (4) of the paper (refine_lambda.h):
///
/// ```text
/// λ₁² - 2b₁₂λ₁λ₂ + λ₂² - a₁₂ = 0
/// λ₁² - 2b₁₃λ₁λ₃ + λ₃² - a₁₃ = 0
/// λ₂² - 2b₂₃λ₂λ₃ + λ₃² - a₂₃ = 0
/// ```
///
/// Stops early when the sum of the absolute residuals is below 1e-10.
fn gauss_newton_refine_lambda(lambda: &mut [f64; 3], a12: f64, a13: f64, a23: f64, b12: f64, b13: f64, b23: f64) {
    let [mut l1, mut l2, mut l3] = *lambda;

    for _ in 0..REFINE_LAMBDA_ITERATIONS {
        let l1_sq = l1 * l1;
        let l2_sq = l2 * l2;
        let l3_sq = l3 * l3;

        // Residuals r(Λ) = λᵢ² - 2bᵢⱼλᵢλⱼ + λⱼ² - aᵢⱼ.
        let r1 = l1_sq - 2.0 * b12 * l1 * l2 + l2_sq - a12;
        let r2 = l1_sq - 2.0 * b13 * l1 * l3 + l3_sq - a13;
        let r3 = l2_sq - 2.0 * b23 * l2 * l3 + l3_sq - a23;

        // Good enough.
        if r1.abs() + r2.abs() + r3.abs() < 1e-10 {
            break;
        }

        //                   ⎛ λ₁-b₁₂λ₂  λ₂-b₁₂λ₁  0       ⎞
        // Jᵢⱼ = ∂rᵢ/∂λⱼ = 2 ⎜ λ₁-b₁₃λ₃  0         λ₃-b₁₃λ₁⎟
        //                   ⎝ 0         λ₂-b₂₃λ₃  λ₃-b₂₃λ₂⎠
        let j0 = l1 - b12 * l2; // ½∂r₁/∂λ₁
        let j1 = l2 - b12 * l1; // ½∂r₁/∂λ₂
        let j3 = l1 - b13 * l3; // ½∂r₂/∂λ₁
        let j5 = l3 - b13 * l1; // ½∂r₂/∂λ₃
        let j7 = l2 - b23 * l3; // ½∂r₃/∂λ₂
        let j8 = l3 - b23 * l2; // ½∂r₃/∂λ₃

        // 4 / det(J), with det(J) = 8 det(½J).
        let det = 0.5 / (-j0 * j5 * j7 - j1 * j3 * j8);

        // Λ = Λ - J⁻¹ r(Λ), J⁻¹ = adj(J) / det(J).
        l1 -= det * (-j5 * j7 * r1 - j1 * j8 * r2 + j1 * j5 * r3);
        l2 -= det * (-j3 * j8 * r1 + j0 * j8 * r2 - j0 * j5 * r3);
        l3 -= det * (j3 * j7 * r1 - j0 * j7 * r2 - j1 * j3 * r3);
    }

    *lambda = [l1, l2, l3];
}

// Small helpers written out as in vec.h, mat.h and the macros of
// lambdatwist_p3p.h, so that the arithmetic is the source's, operation for
// operation. Matrices are row-major `[f64; 9]`.

/// `v / |v|` (vec3_normalise).
fn normalise(v: DVec3) -> DVec3 {
    let rnorm = 1.0 / (v.x * v.x + v.y * v.y + v.z * v.z).sqrt();
    DVec3::new(v.x * rnorm, v.y * rnorm, v.z * rnorm)
}

/// `x - y` (VEC3_SUB, vec3_sub).
fn sub(x: DVec3, y: DVec3) -> DVec3 {
    DVec3::new(x.x - y.x, x.y - y.y, x.z - y.z)
}

/// `x · y` (VEC3_DOT).
fn dot(x: DVec3, y: DVec3) -> f64 {
    x.x * y.x + x.y * y.y + x.z * y.z
}

/// `a x` (VEC3_SCALE).
fn scale(a: f64, x: DVec3) -> DVec3 {
    DVec3::new(a * x.x, a * x.y, a * x.z)
}

/// MIX(n, m) = (n, m, n ⨯ m): the matrix with these columns.
fn mix(n: DVec3, m: DVec3) -> [f64; 9] {
    [
        n.x, m.x, n.y * m.z - n.z * m.y, //
        n.y, m.y, n.z * m.x - n.x * m.z, //
        n.z, m.z, n.x * m.y - n.y * m.x,
    ]
}

/// The inverse of a row-major 3x3 matrix by its adjugate (mat3_invert).
fn mat3_invert(a: [f64; 9]) -> [f64; 9] {
    let [a00, a01, a02, a10, a11, a12, a20, a21, a22] = a;

    let m00 = a11 * a22 - a12 * a21;
    let m01 = a02 * a21 - a01 * a22;
    let m02 = a01 * a12 - a02 * a11;
    let m10 = a12 * a20 - a10 * a22;
    let m11 = a00 * a22 - a02 * a20;
    let m12 = a02 * a10 - a00 * a12;
    let m20 = a10 * a21 - a11 * a20;
    let m21 = a01 * a20 - a00 * a21;
    let m22 = a00 * a11 - a01 * a10;

    let idet = 1.0 / (a00 * m00 + a01 * m10 + a02 * m20);

    [m00, m01, m02, m10, m11, m12, m20, m21, m22].map(|m| m * idet)
}

/// The product of two row-major 3x3 matrices (mat3_mul).
fn mat3_mul(a: &[f64; 9], b: &[f64; 9]) -> [f64; 9] {
    [
        a[0] * b[0] + a[1] * b[3] + a[2] * b[6],
        a[0] * b[1] + a[1] * b[4] + a[2] * b[7],
        a[0] * b[2] + a[1] * b[5] + a[2] * b[8],
        a[3] * b[0] + a[4] * b[3] + a[5] * b[6],
        a[3] * b[1] + a[4] * b[4] + a[5] * b[7],
        a[3] * b[2] + a[4] * b[5] + a[5] * b[8],
        a[6] * b[0] + a[7] * b[3] + a[8] * b[6],
        a[6] * b[1] + a[7] * b[4] + a[8] * b[7],
        a[6] * b[2] + a[7] * b[5] + a[8] * b[8],
    ]
}

/// A row-major 3x3 matrix times a column vector (mat3vec3_mul).
fn mat3_vec3_mul(m: &[f64; 9], v: DVec3) -> DVec3 {
    DVec3::new(
        m[0] * v.x + m[1] * v.y + m[2] * v.z,
        m[3] * v.x + m[4] * v.y + m[5] * v.z,
        m[6] * v.x + m[7] * v.y + m[8] * v.z,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 64-bit linear congruential generator (Knuth's MMIX constants).
    struct Lcg(u64);

    impl Lcg {
        fn unit(&mut self) -> f64 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (self.0 >> 11) as f64 / (1u64 << 53) as f64
        }

        fn range(&mut self, lo: f64, hi: f64) -> f64 {
            lo + (hi - lo) * self.unit()
        }

        /// A uniformly distributed rotation (Shoemake's method).
        fn rotation(&mut self) -> DQuat {
            let (u1, u2, u3) = (self.unit(), self.unit(), self.unit());
            let tau = std::f64::consts::TAU;
            let (a, b) = ((1.0 - u1).sqrt(), u1.sqrt());
            DQuat::from_xyzw(a * (tau * u2).sin(), a * (tau * u2).cos(), b * (tau * u3).sin(), b * (tau * u3).cos())
                .normalize()
        }
    }

    /// A camera-from-model pose and three model points like LEDs on an
    /// 11 cm ring, the model 0.3 to 1.5 m in front of a camera that looks
    /// down -Z.
    struct Case {
        rotation: DQuat,
        translation: DVec3,
        points: [DVec3; 3],
    }

    impl Case {
        fn random(rng: &mut Lcg) -> Case {
            let radius = 0.055;
            let a0 = rng.range(0.0, std::f64::consts::TAU);
            let a1 = a0 + rng.range(0.5, 1.6);
            let a2 = a1 + rng.range(0.5, 1.6);
            let points = [a0, a1, a2].map(|a| DVec3::new(radius * a.cos(), radius * a.sin(), rng.range(-0.01, 0.01)));
            let z = -rng.range(0.3, 1.5);
            let translation = DVec3::new(z * rng.range(-0.4, 0.4), z * rng.range(-0.4, 0.4), z);
            Case { rotation: rng.rotation(), translation, points }
        }

        fn camera_points(&self) -> [DVec3; 3] {
            self.points.map(|p| self.rotation * p + self.translation)
        }

        /// Bearings of arbitrary lengths towards the points.
        fn rays(&self, rng: &mut Lcg) -> [DVec3; 3] {
            self.camera_points().map(|p| p.normalize() * rng.range(0.2, 5.0))
        }

        /// Well conditioned: the camera not near the plane of the points
        /// (seen edge-on they are nearly collinear in the image) and not
        /// near the danger cylinder, where two solutions meet.
        fn well_conditioned(&self) -> bool {
            let [p1, p2, p3] = self.points;
            let (u, v) = (p2 - p1, p3 - p1);
            let n = u.cross(v);
            // Circumcentre of the triangle.
            let centre = p1 + (u.length_squared() * v - v.length_squared() * u).cross(n) / (2.0 * n.length_squared());
            let circumradius = (p1 - centre).length();
            let normal = n.normalize();
            let camera = self.rotation.inverse() * -self.translation;
            let offset = camera - centre;
            let along = offset.dot(normal);
            let from_axis = (offset - along * normal).length();
            along.abs() > 0.2 * offset.length() && (from_axis - circumradius).abs() > 0.3 * circumradius
        }
    }

    fn rotation_error(a: &DMat3, b: &DMat3) -> f64 {
        (*a - *b).to_cols_array().iter().fold(0.0f64, |m, v| m.max(v.abs()))
    }

    fn assert_sane(solutions: &P3pSolutions) {
        assert!(solutions.len() <= MAX_SOLUTIONS);
        for s in solutions {
            assert!(s.rotation.is_finite() && s.translation.is_finite(), "{s:?}");
            assert!(s.depths.iter().all(|&l| l.is_finite() && l > 0.0), "{s:?}");
            assert!(s.rotation_quat().is_finite(), "{s:?}");
        }
    }

    #[test]
    fn p3p_cubic_finds_known_roots() {
        let f = |b: f64, c: f64, d: f64, x: f64| x * (x * (x + b) + c) + d;

        // (x - 1)(x - 2)(x - 3): three roots; the start left of the
        // maximum leads to the outer root 1 (derivative 2, as large as at 3).
        let r = reduced_cubic_real_root(-6.0, 11.0, -6.0);
        assert!((r - 1.0).abs() < 1e-9, "{r}");

        // (x + 2)(x - 0.5)(x - 4) = x³ - 2.5x² - 7x + 4: f(cl) > 0 at the
        // maximum, so the leftmost root.
        let r = reduced_cubic_real_root(-2.5, -7.0, 4.0);
        assert!((r + 2.0).abs() < 1e-9, "{r}");

        // (x - 5)(x² + 1) = x³ - 5x² + x - 5: one real root, with critical
        // points (b² > 3c) and f(cl) < 0, so from right of the minimum.
        let r = reduced_cubic_real_root(-5.0, 1.0, -5.0);
        assert!((r - 5.0).abs() < 1e-9, "{r}");

        // x³ + x + 1: monotonic (b² < 3c), one real root.
        let r = reduced_cubic_real_root(0.0, 1.0, 1.0);
        assert!(f(0.0, 1.0, 1.0, r).abs() < 1e-10, "{r}");
        assert!((r + 0.682_327_803_828_019_3).abs() < 1e-9, "{r}");

        // (x - 0.5)³: b² = 3c, the start -b/3 is the triple root.
        let r = reduced_cubic_real_root(-1.5, 0.75, -0.125);
        assert_eq!(r, 0.5);

        // The case recorded as a failure in a comment of cubic.h.
        let (b, c, d) = (0.000144, -2.460081, 1.747825);
        let r = reduced_cubic_real_root(b, c, d);
        assert!(f(b, c, d, r).abs() < 1e-10, "{r} {}", f(b, c, d, r));

        // Scaled roots: (x - 1000)(x + 0.001)(x - 3).
        let (b, c, d) = (-(1000.0 - 0.001 + 3.0), 1000.0 * -0.001 + 1000.0 * 3.0 - 0.001 * 3.0, -(1000.0 * -0.001 * 3.0));
        let r = reduced_cubic_real_root(b, c, d);
        let near = [1000.0, -0.001, 3.0].iter().any(|root| (r - root).abs() < 1e-6 * root.abs().max(1.0));
        assert!(near, "{r}");
    }

    #[test]
    fn p3p_quadratic_roots() {
        assert_eq!(quadratic_real_roots(2.0, -6.0, 4.0), Some((2.0, 1.0)));
        assert_eq!(quadratic_real_roots(1.0, 0.0, 1.0), None);
        assert_eq!(reduced_quadratic_real_roots(-2.0, 1.0), Some((1.0, 1.0)));
    }

    #[test]
    fn p3p_eigen_decomposition_with_known_zero() {
        let mut rng = Lcg(7);
        for _ in 0..200 {
            let q = rng.rotation();
            let (u, v) = (q * DVec3::X, q * DVec3::Y);
            let (s1, s2) = (rng.range(0.5, 3.0), -rng.range(0.1, 2.0));
            let m = s1 * DMat3::from_cols(u * u.x, u * u.y, u * u.z) + s2 * DMat3::from_cols(v * v.x, v * v.y, v * v.z);
            let (e, sigma) = eig3x3known0([m.x_axis.x, m.y_axis.x, m.z_axis.x, m.y_axis.y, m.z_axis.y, m.z_axis.z]);
            let (big, small) = if s1.abs() > s2.abs() { (s1, s2) } else { (s2, s1) };
            assert!((sigma[0] - big).abs() < 1e-9 && (sigma[1] - small).abs() < 1e-9, "{sigma:?} {s1} {s2}");
            for (col, s) in [(0, sigma[0]), (1, sigma[1])] {
                let ev = DVec3::new(e[col], e[3 + col], e[6 + col]);
                assert!((ev.length() - 1.0).abs() < 1e-12);
                assert!((m * ev - s * ev).length() < 1e-8, "{ev} {s}");
            }
        }
    }

    #[test]
    fn p3p_recovers_random_led_ring_poses() {
        let mut rng = Lcg(0x5eed_2026_1201);
        let mut tested = 0;
        let mut worst = 0.0f64;
        while tested < 5000 {
            let case = Case::random(&mut rng);
            if !case.well_conditioned() {
                continue;
            }
            tested += 1;
            let rays = case.rays(&mut rng);
            let solutions = p3p(rays, case.points);
            assert_sane(&solutions);

            let r_true = DMat3::from_quat(case.rotation);
            let t_true = case.translation;
            let best = solutions
                .iter()
                .map(|s| rotation_error(&s.rotation, &r_true).max((s.translation - t_true).length() / t_true.length()))
                .fold(f64::INFINITY, f64::min);
            worst = worst.max(best);
            assert!(best < 1e-6, "case {tested}: best error {best}, {} solutions", solutions.len());

            // Every solution, true or not, explains the observations.
            for s in &solutions {
                let scale = s.translation.length();
                for i in 0..3 {
                    let p = s.rotation * case.points[i] + s.translation;
                    let on_ray = s.depths[i] * rays[i].normalize();
                    assert!((p - on_ray).length() < 1e-6 * scale, "case {tested}: {p} vs {on_ray}");
                }
                let orthonormality = rotation_error(&(s.rotation.transpose() * s.rotation), &DMat3::IDENTITY);
                assert!(orthonormality < 1e-6, "case {tested}: {orthonormality}");
                assert!(s.rotation.determinant() > 0.0);
            }

            // The quaternion and the isometry agree with the matrix.
            let iso = solutions
                .iter()
                .find(|s| rotation_error(&s.rotation, &r_true) < 1e-6)
                .map(P3pSolution::camera_from_model)
                .unwrap();
            for p in case.points {
                let expect = case.rotation * p + t_true;
                assert!((iso.transform_point(p) - expect).length() < 1e-6 * t_true.length());
            }
        }
        assert!(worst < 1e-6, "worst {worst}");
    }

    #[test]
    fn p3p_near_degenerate_inputs_stay_finite() {
        let mut rng = Lcg(42);
        let rotation = DQuat::from_rotation_y(0.4) * DQuat::from_rotation_x(-0.3);
        let translation = DVec3::new(0.05, -0.02, -0.7);
        let project = |points: [DVec3; 3]| points.map(|p| rotation * p + translation);
        let x1 = DVec3::new(0.05, 0.0, 0.0);
        let x2 = DVec3::new(-0.04, 0.02, 0.0);
        let mid = 0.5 * (x1 + x2);
        let across = DVec3::new(-0.02, -0.09, 0.01).normalize();

        // Nearly and exactly collinear points.
        for eps in [0.0, 1e-15, 1e-12, 1e-9, 1e-7, 1e-5, 1e-4, 1e-3] {
            let points = [x1, x2, mid + eps * across];
            assert_sane(&p3p(project(points), points));
            // Collinear and also off the middle.
            let points = [x1, x2, x1 + 1.7 * (x2 - x1) + eps * across];
            assert_sane(&p3p(project(points), points));
        }

        // Repeated points, repeated and opposite rays, zero and non-finite
        // input.
        let x3 = DVec3::new(0.0, -0.05, 0.005);
        let good = [x1, x2, x3];
        let rays = project(good);
        assert_sane(&p3p(project([x1, x1, x3]), [x1, x1, x3]));
        assert_sane(&p3p([rays[0], rays[0], rays[2]], good));
        assert_sane(&p3p([rays[0], -rays[0], rays[2]], good));
        assert_sane(&p3p([rays[0], rays[1], DVec3::ZERO], good));
        assert_sane(&p3p([rays[0], rays[1], DVec3::NAN], good));
        assert_sane(&p3p(rays, [x1, x2, DVec3::NAN]));
        assert_sane(&p3p(rays, [x1, x2, DVec3::INFINITY]));
        assert_sane(&p3p([DVec3::Z; 3], [DVec3::ZERO; 3]));
        assert_sane(&p3p(rays, [DVec3::ZERO; 3]));

        // Random poses: seen edge-on, and on the danger cylinder.
        for _ in 0..2000 {
            let case = Case::random(&mut rng);
            let [p1, p2, p3] = case.points;
            let normal = (p2 - p1).cross(p3 - p1).normalize();
            let centre = (p1 + p2 + p3) / 3.0;
            // Move the model so that the camera lies in its plane.
            let camera = case.rotation.inverse() * -case.translation;
            let in_plane = camera - (camera - centre).dot(normal) * normal;
            let shift = case.rotation * (in_plane - camera);
            let edge_on = Case { translation: case.translation - shift, ..case };
            let rays = edge_on.rays(&mut rng);
            assert_sane(&p3p(rays, edge_on.points));
        }
        for _ in 0..2000 {
            // The camera above the circle through the points, at the
            // circumradius from its axis: on the danger cylinder.
            let points = [0.0f64, 2.1, 4.0].map(|a| DVec3::new(0.055 * a.cos(), 0.055 * a.sin(), 0.0));
            let side = rng.range(0.0, std::f64::consts::TAU);
            let height = rng.range(0.3, 1.5);
            let camera = DVec3::new(0.055 * side.cos(), 0.055 * side.sin(), height);
            let rotation = rng.rotation();
            let case = Case { rotation, translation: -(rotation * camera), points };
            let rays = case.rays(&mut rng);
            assert_sane(&p3p(rays, case.points));
        }
    }

    #[test]
    fn p3p_ten_thousand_solves_finish() {
        let mut rng = Lcg(1234);
        let mut inputs = Vec::with_capacity(10_000);
        while inputs.len() < 10_000 {
            let case = Case::random(&mut rng);
            if case.well_conditioned() {
                inputs.push((case.rays(&mut rng), case.points));
            }
        }
        let mut total = 0;
        for &(rays, points) in &inputs {
            total += std::hint::black_box(p3p(std::hint::black_box(rays), std::hint::black_box(points))).len();
        }
        assert!(total >= inputs.len(), "{total}");
    }
}

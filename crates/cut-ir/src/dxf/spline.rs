use crate::geom::{Pt, Segment};

const WEIGHT_TOL: f64 = 1e-6;
const KNOT_EPS: f64 = 1e-12;
const CLOSE_EPS: f64 = 1e-5;

/// Result of converting a DXF `SPLINE` entity into exact `cut-ir` segments.
pub(crate) enum SplineOutcome {
    Segments {
        segments: Vec<Segment>,
        closed: bool,
    },
    Unsupported {
        tag: &'static str,
        reason: String,
    },
}

/// Decomposes a DXF `SPLINE` into exact `Segment::Line` (degree 1) or `Segment::CubicBez`
/// (degrees 2 and 3 via exact Boehm knot insertion) with zero polyline flattening.
pub(crate) fn decompose_spline(
    degree: usize,
    knots: &[f64],
    control_points: &[Pt],
    weights: &[f64],
    flags: i32,
    remaining_segment_budget: usize,
) -> Result<SplineOutcome, String> {
    // Reject rational B-splines (varying or non-positive weights).
    if let Some(&first_w) = weights.first() {
        if !first_w.is_finite() || first_w <= 0.0 {
            return Ok(SplineOutcome::Unsupported {
                tag: "SPLINE_RATIONAL",
                reason: "DXF SPLINE has non-positive or invalid rational weight".to_string(),
            });
        }
        if weights
            .iter()
            .any(|&w| !w.is_finite() || w <= 0.0 || (w - first_w).abs() > WEIGHT_TOL)
        {
            return Ok(SplineOutcome::Unsupported {
                tag: "SPLINE_RATIONAL",
                reason: "Rational NURBS SPLINE with varying weights is not supported as exact cubic Bezier geometry".to_string(),
            });
        }
    }

    if control_points.is_empty() {
        return Ok(SplineOutcome::Unsupported {
            tag: "SPLINE_FIT_ONLY",
            reason: "DXF SPLINE has no control points (fit-points-only spline)".to_string(),
        });
    }

    if degree == 0 || degree > 3 {
        return Ok(SplineOutcome::Unsupported {
            tag: "SPLINE_UNSUPPORTED_DEGREE",
            reason: format!("DXF SPLINE degree {degree} is outside supported range 1..=3"),
        });
    }

    let n = control_points.len();
    if n < degree + 1 {
        return Ok(SplineOutcome::Unsupported {
            tag: "SPLINE_UNSUPPORTED_DEGREE",
            reason: format!(
                "DXF SPLINE has {n} control points, fewer than degree + 1 ({})",
                degree + 1
            ),
        });
    }

    let closed_flag = (flags & 1) != 0;

    // Degree 1: exact piecewise linear polyline across control points.
    if degree == 1 {
        let needed = if closed_flag { n } else { n.saturating_sub(1) };
        if needed > remaining_segment_budget {
            return Err(format!(
                "degree-1 SPLINE requires {needed} segments, exceeding budget {remaining_segment_budget}"
            ));
        }
        let mut segments = Vec::with_capacity(needed);
        for pair in control_points.windows(2) {
            segments.push(Segment::Line {
                start: pair[0],
                end: pair[1],
            });
        }
        let closed = if closed_flag {
            if let Some((&first, &last)) = control_points
                .first()
                .zip(control_points.last())
                .filter(|&(&f, &l)| l.distance_to(f) > CLOSE_EPS)
            {
                segments.push(Segment::Line {
                    start: last,
                    end: first,
                });
            }
            true
        } else {
            false
        };
        return Ok(SplineOutcome::Segments { segments, closed });
    }

    // Degree 2 or 3: validate knot vector length == n + p + 1 and monotonic non-decreasing order.
    let expected_knots = n + degree + 1;
    if knots.len() != expected_knots {
        return Ok(SplineOutcome::Unsupported {
            tag: "SPLINE_UNSUPPORTED_DEGREE",
            reason: format!(
                "DXF SPLINE knot count {} does not match control_points + degree + 1 ({expected_knots})",
                knots.len()
            ),
        });
    }
    for pair in knots.windows(2) {
        if !pair[0].is_finite() || !pair[1].is_finite() || pair[1] + KNOT_EPS < pair[0] {
            return Ok(SplineOutcome::Unsupported {
                tag: "SPLINE_UNSUPPORTED_DEGREE",
                reason: "DXF SPLINE has non-monotonic or invalid knot vector".to_string(),
            });
        }
    }

    let u_start = knots[degree];
    let u_end = knots[n];
    if u_end <= u_start + KNOT_EPS {
        return Ok(SplineOutcome::Segments {
            segments: Vec::new(),
            closed: false,
        });
    }

    // Collect distinct breakpoints in [u_start, u_end] along with their current multiplicities.
    let mut breakpoints: Vec<(f64, usize)> = Vec::new();
    for &u in &knots[degree..=n] {
        let clamped_u = u.clamp(u_start, u_end);
        if breakpoints
            .last()
            .is_some_and(|&(prev_u, _)| (clamped_u - prev_u).abs() <= KNOT_EPS)
        {
            continue;
        }
        let mult = count_multiplicity(knots, clamped_u);
        breakpoints.push((clamped_u, mult));
    }

    // Pre-check output span count against remaining segment budget before inserting knots.
    let span_count = breakpoints.len().saturating_sub(1);
    if span_count == 0 {
        return Ok(SplineOutcome::Segments {
            segments: Vec::new(),
            closed: false,
        });
    }
    if span_count > remaining_segment_budget {
        return Err(format!(
            "SPLINE decomposes into {span_count} Bezier spans, exceeding budget {remaining_segment_budget}"
        ));
    }

    let mut work_knots = knots.to_vec();
    let mut work_ctrl = control_points.to_vec();

    // Exact Boehm knot insertion: raise every breakpoint in [u_start, u_end] to multiplicity `degree`.
    for (bp, mult) in breakpoints {
        let insertions = degree.saturating_sub(mult);
        for _ in 0..insertions {
            insert_knot_boehm(degree, &mut work_knots, &mut work_ctrl, bp);
        }
    }

    // Extract each non-zero knot span [U[s], U[s + 1]] inside [u_start, u_end].
    let mut segments: Vec<Segment> = Vec::with_capacity(span_count);
    let max_s = work_knots.len().saturating_sub(degree + 1);
    for s in degree..max_s {
        let u0 = work_knots[s];
        let u1 = work_knots[s + 1];
        if u1 <= u0 + KNOT_EPS {
            continue;
        }
        if u1 <= u_start + KNOT_EPS || u0 >= u_end - KNOT_EPS {
            continue;
        }
        if s < degree || s >= work_ctrl.len() {
            continue;
        }

        if degree == 3 {
            let p0 = work_ctrl[s - 3];
            let p1 = work_ctrl[s - 2];
            let p2 = work_ctrl[s - 1];
            let p3 = work_ctrl[s];
            segments.push(Segment::CubicBez { p0, p1, p2, p3 });
        } else {
            // Degree 2: exact degree elevation from quadratic (q0, q1, q2) to cubic.
            let q0 = work_ctrl[s - 2];
            let q1 = work_ctrl[s - 1];
            let q2 = work_ctrl[s];
            let c1 = Pt::new(
                q0.x + (2.0 / 3.0) * (q1.x - q0.x),
                q0.y + (2.0 / 3.0) * (q1.y - q0.y),
            );
            let c2 = Pt::new(
                q2.x + (2.0 / 3.0) * (q1.x - q2.x),
                q2.y + (2.0 / 3.0) * (q1.y - q2.y),
            );
            segments.push(Segment::CubicBez {
                p0: q0,
                p1: c1,
                p2: c2,
                p3: q2,
            });
        }
    }

    let mut closed = closed_flag;
    if let (Some(first), Some(last)) = (segments.first(), segments.last()) {
        let start_pt = first.start();
        let end_pt = last.end();
        if end_pt.distance_to(start_pt) <= CLOSE_EPS {
            closed = true;
        } else if closed_flag && segments.len() < remaining_segment_budget {
            segments.push(Segment::Line {
                start: end_pt,
                end: start_pt,
            });
        }
    }

    Ok(SplineOutcome::Segments { segments, closed })
}

fn count_multiplicity(knots: &[f64], u: f64) -> usize {
    knots.iter().filter(|&&k| (k - u).abs() <= KNOT_EPS).count()
}

/// Inserts a single knot `u` into a degree-`p` B-spline `(knots, ctrl)` via Boehm's exact
/// knot-insertion recurrence.
fn insert_knot_boehm(p: usize, knots: &mut Vec<f64>, ctrl: &mut Vec<Pt>, u: f64) {
    let n = ctrl.len();
    if knots.len() != n + p + 1 {
        return;
    }

    // Locate active span `k` in `p..n` (Piegl & Tiller Algorithm A2.1):
    // - At the right domain boundary `u >= knots[n] - KNOT_EPS`, use `k = n - 1`.
    // - Otherwise locate `k` with `knots[k] <= u < knots[k + 1]`.
    let k = if u >= knots[n] - KNOT_EPS {
        n - 1
    } else {
        let mut found: Option<usize> = None;
        for idx in p..n {
            if knots[idx] <= u + KNOT_EPS && u + KNOT_EPS < knots[idx + 1] {
                found = Some(idx);
            }
        }
        match found {
            Some(idx) => idx,
            None => return,
        }
    };
    if k < p || k >= n {
        return;
    }

    let mut new_ctrl: Vec<Pt> = Vec::with_capacity(n + 1);
    for i in 0..=n {
        if i <= k - p {
            new_ctrl.push(ctrl[i]);
        } else if i <= k {
            let denom = knots[i + p] - knots[i];
            let alpha = if denom.abs() > KNOT_EPS {
                ((u - knots[i]) / denom).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let prev = ctrl[i - 1];
            let curr = ctrl[i];
            new_ctrl.push(Pt::new(
                (1.0 - alpha) * prev.x + alpha * curr.x,
                (1.0 - alpha) * prev.y + alpha * curr.y,
            ));
        } else {
            new_ctrl.push(ctrl[i - 1]);
        }
    }

    knots.insert(k + 1, u);
    *ctrl = new_ctrl;
}

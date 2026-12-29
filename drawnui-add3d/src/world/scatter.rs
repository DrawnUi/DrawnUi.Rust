//! Seeded, bounded rejection sampling over an XZ rectangle.
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScatterPoint {
    pub x: f32,
    pub z: f32,
    /// Original attempt number, stable even if earlier candidates are rejected.
    pub index: usize,
    key: u64,
}

// SplitMix64 finalizer. All channels use explicit integer operations so native and
// WebAssembly generate the same 24-bit fractions without a mutable RNG stream.
fn mix(mut x: u64) -> u64 {
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
    x ^ (x >> 31)
}
fn sample(key: u64, channel: u64) -> f32 {
    (mix(key.wrapping_add(channel.wrapping_mul(0x9e3779b97f4a7c15))) >> 40) as f32 / 16777216.
}
impl ScatterPoint {
    /// Stable [0,1) value for yaw, size, species, color or other independent choices.
    pub fn random(&self, channel: u32) -> f32 {
        sample(self.key, channel as u64 + 2)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Scatter2D {
    seed: u64,
    min: [f32; 2],
    max: [f32; 2],
    spacing: f64,
}

impl Scatter2D {
    /// Bounds are [x,z], minimum inclusive and maximum exclusive. Zero spacing disables separation.
    pub fn new(
        seed: u64,
        min: [f32; 2],
        max: [f32; 2],
        min_spacing: f32,
    ) -> Result<Self, &'static str> {
        if !min_spacing.is_finite() || min_spacing < 0. {
            return Err("spacing must be finite and nonnegative");
        }
        for i in 0..2 {
            if !min[i].is_finite() || !max[i].is_finite() || max[i] <= min[i] {
                return Err("expected finite increasing XZ bounds");
            }
            if min_spacing > 0. && (max[i] as f64 - min[i] as f64) / min_spacing as f64 > 1e12 {
                return Err("domain too large relative to spacing");
            }
        }
        Ok(Self {
            seed,
            min,
            max,
            spacing: min_spacing as f64,
        })
    }

    /// Try exactly this many candidates, returning accepted points in generation order.
    /// Terrain filter runs before spacing. Rejected points never occupy a cell.
    pub fn generate(
        &self,
        attempts: usize,
        mut allowed: impl FnMut(&ScatterPoint) -> bool,
    ) -> Vec<ScatterPoint> {
        let mut points: Vec<ScatterPoint> = Vec::new();
        // Sparse cells, with one linked list per occupied cell. Hash traversal order
        // never affects decisions and storage scales with accepted points only.
        let mut cells = HashMap::<(i64, i64), usize>::new();
        let mut previous = Vec::new();
        let spacing = self.spacing;
        let distance2 = spacing * spacing;
        'candidate: for index in 0..attempts {
            let key = mix(self
                .seed
                .wrapping_add((index as u64 + 1).wrapping_mul(0xd1342543de82ef95)));
            let coord = |axis: usize| {
                let lo = self.min[axis] as f64;
                let hi = self.max[axis];
                ((lo + (hi as f64 - lo) * sample(key, axis as u64) as f64) as f32)
                    .min(hi.next_down())
            };
            let p = ScatterPoint {
                x: coord(0),
                z: coord(1),
                index,
                key,
            };
            if !allowed(&p) {
                continue;
            }
            if spacing > 0. {
                let x = ((p.x as f64 - self.min[0] as f64) / spacing) as i64;
                let z = ((p.z as f64 - self.min[1] as f64) / spacing) as i64;
                for ix in x - 1..=x + 1 {
                    for iz in z - 1..=z + 1 {
                        let mut at = cells.get(&(ix, iz)).copied();
                        while let Some(j) = at {
                            let q = points[j];
                            let dx = p.x as f64 - q.x as f64;
                            let dz = p.z as f64 - q.z as f64;
                            if dx * dx + dz * dz < distance2 {
                                continue 'candidate;
                            }
                            at = previous[j];
                        }
                    }
                }
                previous.push(cells.insert((x, z), points.len()));
            }
            points.push(p);
        }
        points
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scatter_matches_brute_force_on_filtered_domain() {
        let domain = |spacing| Scatter2D::new(0, [-30., -40.], [10., 50.], spacing).unwrap();
        let filter = |p: &ScatterPoint| p.x.abs() > 2. && p.random(13) > 0.2;
        let result = domain(2.5).generate(2000, filter);
        let mut expected: Vec<ScatterPoint> = vec![];
        for p in domain(0.).generate(2000, filter) {
            if expected.iter().all(|q| {
                (p.x as f64 - q.x as f64).powi(2) + (p.z as f64 - q.z as f64).powi(2) >= 6.25
            }) {
                expected.push(p);
            }
        }
        assert_eq!(result, expected);
        assert!(result.len() > 200);
        assert!(
            result
                .iter()
                .all(|p| (-30.0..10.).contains(&p.x) && (-40.0..50.).contains(&p.z))
        );
        assert!(result.starts_with(&domain(2.5).generate(500, filter)));
    }
    #[test]
    fn scatter_channels_and_rejection_are_stable() {
        let gen_points = |seed| Scatter2D::new(seed, [0.; 2], [1.; 2], 0.).unwrap();
        let all = gen_points(42).generate(100, |_| true);
        assert_ne!(all, gen_points(43).generate(100, |_| true));
        for p in gen_points(42).generate(100, |p| p.index % 2 == 0) {
            assert_eq!(p, all[p.index]);
            assert!((0.0..1.).contains(&p.random(u32::MAX)));
            assert_ne!(p.random(0), p.random(1));
        }
        assert!(gen_points(42).generate(100, |_| false).is_empty());
        assert!(Scatter2D::new(5, [1.; 2], [0.; 2], 1.).is_err());
        assert!(Scatter2D::new(5, [0.; 2], [1.; 2], f32::NAN).is_err());
    }
}

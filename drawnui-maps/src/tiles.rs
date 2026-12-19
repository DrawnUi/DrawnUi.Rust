//! Web Mercator and slippy-map tile math (z/x/y, 256-point tiles), no engine types.

use std::f64::consts::PI;

/// Points per tile edge.
pub const TILE: f64 = 256.0;
/// Web Mercator's latitude limit.
pub const MAX_LAT: f64 = 85.051_128_779_806_59;

/// A point of the world at zoom 0 in units of one 256-point tile: x and y from 0 to 1.
pub fn to_unit(lat: f64, lon: f64) -> (f64, f64) {
    let lat = lat.clamp(-MAX_LAT, MAX_LAT).to_radians();
    let x = (lon + 180.0) / 360.0;
    let y = (1.0 - (lat.tan() + 1.0 / lat.cos()).ln() / PI) / 2.0;
    (x, y)
}

/// The latitude and longitude of a unit point (`to_unit` back).
pub fn from_unit(x: f64, y: f64) -> (f64, f64) {
    let lon = x * 360.0 - 180.0;
    let lat = (PI * (1.0 - 2.0 * y)).sinh().atan().to_degrees();
    (lat, lon)
}

/// World size in points at a zoom (fractional zoom scales between levels).
pub fn world_size(zoom: f64) -> f64 {
    TILE * 2f64.powf(zoom)
}

/// A tile of a level.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TileKey {
    pub z: u8,
    pub x: u32,
    pub y: u32,
}

impl TileKey {
    /// The tile one level up that covers this one.
    pub fn parent(self) -> Option<TileKey> {
        (self.z > 0).then(|| TileKey { z: self.z - 1, x: self.x / 2, y: self.y / 2 })
    }

    /// The address from a template with `{z}`, `{x}`, `{y}`.
    pub fn url(self, template: &str) -> String {
        template.replace("{z}", &self.z.to_string()).replace("{x}", &self.x.to_string()).replace("{y}", &self.y.to_string())
    }
}

/// A tile on screen: its key and its rect in the view, points from the view's top left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub key: TileKey,
    pub left: f64,
    pub top: f64,
    pub size: f64,
}

/// The tiles that cover a view of `width` x `height` points centered on `center` (unit point) at
/// `zoom`, from level `level` (the zoom rounded and clamped to the source's levels). Columns wrap
/// around the world; rows past the poles are left out.
pub fn visible(center: (f64, f64), zoom: f64, level: u8, width: f64, height: f64) -> Vec<Placed> {
    let world = world_size(zoom);
    let n = 1u32 << level;
    let size = world / n as f64;
    let (cx, cy) = (center.0 * world, center.1 * world);
    let (left, top) = (cx - width / 2.0, cy - height / 2.0);
    let (x0, x1) = ((left / size).floor() as i64, ((left + width) / size).ceil() as i64);
    let (y0, y1) = ((top / size).floor().max(0.0) as i64, ((top + height) / size).ceil().min(n as f64) as i64);
    let mut out = Vec::with_capacity(((x1 - x0) * (y1 - y0).max(0)).max(0) as usize);
    for ty in y0..y1 {
        for tx in x0..x1 {
            let x = tx.rem_euclid(n as i64) as u32;
            out.push(Placed { key: TileKey { z: level, x, y: ty as u32 }, left: tx as f64 * size - left, top: ty as f64 * size - top, size });
        }
    }
    out
}

/// The level to load for a zoom: rounded, within the source's levels.
pub fn level(zoom: f64, min: u8, max: u8) -> u8 {
    (zoom.round().max(0.0) as u8).clamp(min, max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unit_round_trips() {
        for (lat, lon) in [(0.0, 0.0), (51.5074, -0.1278), (-33.8688, 151.2093), (84.0, 179.0)] {
            let (x, y) = to_unit(lat, lon);
            let (la, lo) = from_unit(x, y);
            assert!((la - lat).abs() < 1e-9 && (lo - lon).abs() < 1e-9, "{lat},{lon} -> {la},{lo}");
        }
        assert_eq!(to_unit(0.0, 0.0), (0.5, 0.5));
    }

    #[test]
    fn london_tile_at_zoom_10_is_the_known_one() {
        // OSM wiki: 51.5074, -0.1278 at z10 is tile 511/340.
        let (x, y) = to_unit(51.5074, -0.1278);
        let n = 1024.0;
        assert_eq!(((x * n) as u32, (y * n) as u32), (511, 340));
    }

    #[test]
    fn visible_tiles_cover_the_view_and_wrap() {
        let tiles = visible((0.5, 0.5), 2.0, 2, 512.0, 512.0);
        // 512 points at zoom 2 (world 1024): 2 x 2 tiles exactly around the center.
        let keys: Vec<(u32, u32)> = tiles.iter().map(|t| (t.key.x, t.key.y)).collect();
        assert_eq!(keys, [(1, 1), (2, 1), (1, 2), (2, 2)]);
        assert_eq!((tiles[0].left, tiles[0].top, tiles[0].size), (0.0, 0.0, 256.0));
        // At the date line columns wrap to the other side.
        let tiles = visible((0.0, 0.5), 1.0, 1, 256.0, 256.0);
        let xs: Vec<u32> = tiles.iter().map(|t| t.key.x).collect();
        assert!(xs.contains(&1) && xs.contains(&0), "{xs:?}");
        // Past the poles nothing.
        assert!(visible((0.5, 0.0), 1.0, 1, 256.0, 256.0).iter().all(|t| t.key.y < 2));
    }

    #[test]
    fn fractional_zoom_scales_tiles_and_levels_clamp() {
        let tiles = visible((0.5, 0.5), 2.5, 2, 100.0, 100.0);
        assert!((tiles[0].size - 256.0 * 2f64.sqrt()).abs() < 1e-9);
        assert_eq!(level(2.4, 0, 19), 2);
        assert_eq!(level(2.6, 0, 19), 3);
        assert_eq!(level(21.0, 0, 19), 19);
        assert_eq!(TileKey { z: 5, x: 17, y: 9 }.parent(), Some(TileKey { z: 4, x: 8, y: 4 }));
        assert_eq!(TileKey { z: 3, x: 4, y: 2 }.url("https://tile.openstreetmap.org/{z}/{x}/{y}.png"), "https://tile.openstreetmap.org/3/4/2.png");
    }
}

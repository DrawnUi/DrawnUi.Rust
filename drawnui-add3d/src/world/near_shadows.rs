//! Near shadow maps: one or two small, sharp maps that follow the camera inside the sun's own map
//! ([`World3D::shadow`]), which stays the far one and the one fog and custom shaders read.
use super::*;

/// The side of the round area a map covers fully, as a share of its span: the rest is the band it
/// fades out in.
const FULL: f32 = 0.85;

/// The place of a map that is not there: outside of everything.
pub(crate) const NOWHERE: Vec3 = Vec3::new(0., -1., -1.);

impl World3D {
    /// The spans in use, the smaller first, 0 = no map; `None` = off, nothing is drawn or built.
    pub(crate) fn active_near_shadows(&self) -> Option<[f32; 2]> {
        if !features::DESKTOP || !self.feature_enabled(WorldFeatures3D::NEAR_SHADOWS) {
            return None;
        }
        let far = self.shadow?.span;
        let [a, b] = self.near_shadows.map(|s| if s > 0. && s < far { s } else { 0. });
        let (small, large) = if a == 0. || b == 0. || a == b { (a.max(b), 0.) } else { (a.min(b), a.max(b)) };
        (small > 0.).then_some([small, large])
    }
}

/// Where each near map lies in the far one: the scale, then the shift, from the far map's
/// coordinates (0 to 1) to its own. `view` is the frame's view-projection, `light` the far map's.
/// Depth is the far map's, so a tall caster far up toward the sun is in all of them.
pub(crate) fn places(w: &World3D, view: Mat4, light: Mat4) -> [Option<Vec3>; 2] {
    let (Some(spans), Some(map)) = (w.active_near_shadows(), w.shadow) else {
        return [None; 2];
    };
    let camera = w.render_camera();
    let forward = (camera.target - camera.eye).normalize_or(Vec3::NEG_Z);
    let across = view.row(1).truncate().length() / view.row(0).truncate().length();
    // Half the picture's diagonal, one unit in front of the eye, squared.
    let t2 = (camera.fov_y_degrees.to_radians() / 2.).tan().powi(2) * (1. + across * across);
    let far_center = -light.w_axis.truncate().truncate() * map.span / 2.;
    spans.map(|span| {
        if span == 0. {
            return None;
        }
        // The ball around the nearest part of the view that fits the map: from the eye on when
        // the view is narrow, else as deep as its corners fit.
        let radius = span / 2. * FULL;
        let center = match camera.ortho_height {
            Some(_) => camera.target,
            None => camera.eye + forward * if t2 <= 1. { radius } else { radius / t2.sqrt() },
        };
        // On a grid of its own texels, fixed in the world: shadows do not swim when it moves.
        let texel = span / map.resolution as f32;
        let at = far_center + light.transform_point3(center).truncate() * map.span / 2.;
        let shift = ((at / texel).round() * texel - far_center) / map.span;
        let scale = map.span / span;
        Some(Vec3::new(scale, 0.5 - scale * (0.5 + shift.x), 0.5 - scale * (0.5 + shift.y)))
    })
}

/// The view-projection a near map is drawn with.
pub(crate) fn matrix(light: Mat4, place: Vec3) -> Mat4 {
    let shift = |o: f32| 2. * o + place.x - 1.;
    Mat4::from_translation(Vec3::new(shift(place.y), shift(place.z), 0.)) * Mat4::from_scale(Vec3::new(place.x, place.x, 1.)) * light
}

#[cfg(all(test, not(any(target_os = "ios", target_os = "android"))))]
mod tests {
    use super::*;

    fn world() -> World3D {
        let mut w = World3D::new(Camera3D::perspective(55., 0.1, 1000.));
        w.camera.eye = Vec3::new(3., 2., 40.);
        w.camera.target = Vec3::new(3., 1., 0.);
        w.shadow = Some(ShadowMap3D { resolution: 1024, span: 200., center: Vec3::new(0., 0., -20.), bias: 0.0004, normal_bias: 0.2 });
        w.near_shadows = [50., 12.];
        w
    }

    #[test]
    fn near_maps_cover_what_the_camera_sees_first() {
        let w = world();
        let view = w.camera.view_projection(16. / 9.);
        let light = w.shadow.unwrap().matrix(w.sun_direction);
        let maps = places(&w, view, light).map(Option::unwrap);
        assert_eq!(maps.map(|m| (200. / m.x).round()), [12., 50.], "the smaller first");
        // A picture corner 3 m away, and the middle at 5 m, count fully in the nearest map.
        for (x, y, d) in [(1., 1., 3.), (-1., -1., 3.), (0., 0., 5.)] {
            let ray = |z| view.inverse().project_point3(Vec3::new(x, y, z));
            let p = ray(-1.) + (ray(0.9) - ray(-1.)).normalize() * d;
            let q = light.transform_point3(p) * 0.5 + 0.5;
            let near = q.truncate() * maps[0].x + glam::Vec2::new(maps[0].y, maps[0].z);
            assert!(near.min_element() > 0.05 && near.max_element() < 0.95, "{near}");
            let drawn = matrix(light, maps[0]).transform_point3(p) * 0.5 + 0.5;
            assert!((drawn.truncate() - near).abs().max_element() < 1e-3 && (drawn.z - q.z).abs() < 1e-5);
        }
    }

    #[test]
    fn near_maps_move_by_whole_texels() {
        let mut w = world();
        let of = |w: &World3D| {
            let light = w.shadow.unwrap().matrix(w.sun_direction);
            matrix(light, places(w, w.camera.view_projection(1.5), light)[0].unwrap()).transform_point3(Vec3::ZERO) * 512.
        };
        let before = of(&w);
        for i in 1..20 {
            let step = Vec3::new(0.013, 0.002, -0.031) * i as f32;
            w.camera.eye += step;
            w.camera.target += step;
            let d = of(&w) - before;
            assert!((d.x - d.x.round()).abs() < 0.03 && (d.y - d.y.round()).abs() < 0.03, "{d}");
        }
    }

    #[test]
    fn near_maps_are_off_without_a_smaller_span() {
        let mut w = world();
        for (spans, wanted) in [([0., 0.], None), ([200., 300.], None), ([0., 20.], Some([20., 0.])), ([9., f32::NAN], Some([9., 0.]))] {
            w.near_shadows = spans;
            assert_eq!(w.active_near_shadows(), wanted);
        }
        w.near_shadows = [9., 40.];
        w.set_disabled_features(WorldFeatures3D::NEAR_SHADOWS);
        assert_eq!(w.active_near_shadows(), None);
        w.set_disabled_features(WorldFeatures3D::NONE);
        w.shadow = None;
        assert_eq!(w.active_near_shadows(), None);
    }
}

//! Plays a scene's animations: one main animation (looped, once and back, or held on its last
//! frame), a cross-fade from the one before, and animations layered on top: for other objects, or
//! on some bones only (a mask), partly (a weight) or added to what plays below (additive), as
//! three.js' AnimationMixer does.

use glam::{Quat, Vec3};

use super::scene::{Scene, Track};

pub(super) struct Player {
    /// The main animation.
    pub(super) main: Option<Track>,
    /// The animation the main one fades from, and the seconds the fade has run.
    fading: Option<(Track, f32)>,
    /// Cross-fade length, seconds.
    pub(super) fade: f32,
    /// A once-only animation goes back to this looping one when it ends.
    back_to: Option<usize>,
    /// Animations playing at the same time as the main one.
    layers: Vec<Track>,
    /// How a layer mixes in, per animation (kept while it stops and starts again).
    mixes: Vec<(usize, Mix)>,
    pub(super) playing: bool,
    pub(super) speed: f32,
}

impl Player {
    /// Loops the scene's first animation (none when it has none).
    pub(super) fn new(scene: Option<&Scene>) -> Player {
        let main = scene.filter(|s| !s.animations.is_empty()).map(|_| Track { animation: 0, time: 0.0, looped: true });
        Player { main, fading: None, fade: 0.25, back_to: None, layers: Vec::new(), mixes: Vec::new(), playing: true, speed: 1.0 }
    }

    fn start(&mut self, animation: usize, looped: bool) {
        if let Some(old) = self.main.filter(|_| self.fade > 0.0) {
            self.fading = Some((old, 0.0));
        }
        self.main = Some(Track { animation, time: 0.0, looped });
        self.playing = true;
    }

    /// Ends a fade at once (the first animation shows without one).
    pub(super) fn fade_now(&mut self) {
        self.fading = None;
    }

    /// Loops `animation`, blending into it.
    pub(super) fn play(&mut self, animation: usize) {
        self.back_to = None;
        self.start(animation, true);
    }

    /// Plays `animation` once, then blends back into the looping one that played before it.
    pub(super) fn play_once(&mut self, animation: usize) {
        if let Some(main) = self.main.filter(|m| m.looped) {
            self.back_to = Some(main.animation);
        }
        self.start(animation, false);
    }

    /// Plays `animation` once and stays on its last frame.
    pub(super) fn hold(&mut self, animation: usize) {
        self.back_to = None;
        self.start(animation, false);
    }

    /// Sample one non-looped clip without cross-fade or advancing time.
    pub(super) fn pose_at(&mut self, animation: usize, seconds: f32) {
        self.main = Some(Track { animation, time: seconds.max(0.), looped: false });
        self.fading = None;
        self.back_to = None;
        self.playing = false;
    }

    /// Loops another animation together with the main one.
    pub(super) fn add_layer(&mut self, animation: usize) {
        if !self.layers.iter().any(|l| l.animation == animation) {
            self.layers.push(Track { animation, time: 0.0, looped: true });
        }
        self.playing = true;
    }

    pub(super) fn remove_layer(&mut self, animation: usize) {
        self.layers.retain(|l| l.animation != animation);
    }

    /// How the layer playing `animation` mixes in (set before or while it plays).
    pub(super) fn mix(&mut self, animation: usize) -> &mut Mix {
        let at = match self.mixes.iter().position(|(a, _)| *a == animation) {
            Some(at) => at,
            None => {
                self.mixes.push((animation, Mix::default()));
                self.mixes.len() - 1
            }
        };
        &mut self.mixes[at].1
    }

    /// There is a pose to show, moving or not.
    pub(super) fn shows(&self) -> bool {
        self.main.is_some() || !self.layers.is_empty()
    }

    /// Something moves: the frames go on.
    pub(super) fn busy(&self) -> bool {
        self.fading.is_some() || (self.playing && (self.main.is_some() || !self.layers.is_empty()))
    }

    /// One frame of time. Returns the once-only animation that just ended, if one did.
    pub(super) fn advance(&mut self, scene: &Scene, delta: f32) -> Option<usize> {
        if !self.playing {
            return None;
        }
        let step = delta * self.speed;
        if let Some((track, elapsed)) = &mut self.fading {
            track.time += step;
            *elapsed += delta;
            if *elapsed >= self.fade {
                self.fading = None;
            }
        }
        for layer in &mut self.layers {
            layer.time += step;
        }
        let main = self.main.as_mut()?;
        main.time += step;
        let duration = scene.animations.get(main.animation).map_or(0.0, |a| a.duration);
        if main.looped || main.time < duration {
            return None;
        }
        main.time = duration;
        let ended = main.animation;
        match self.back_to.take() {
            Some(back) => self.start(back, true),
            // Held on its last frame (a death).
            None => self.playing = !self.layers.is_empty(),
        }
        Some(ended)
    }

    pub(super) fn morphs(&self, scene: &Scene) -> crate::morph::Weights {
        let mut state = crate::morph::Weights::new();
        if scene.morphs.rest.is_empty() {
            return state;
        }
        let offsets = |track| scene.morphs.offsets(&scene.animations, track);
        if let Some(main) = self.main {
            state = offsets(main);
            if let Some((from, elapsed)) = self.fading {
                let f = (elapsed / self.fade).clamp(0., 1.);
                for ws in state.values_mut() {
                    for w in ws {
                        *w *= f;
                    }
                }
                for (node, old) in offsets(from) {
                    let v = state.entry(node).or_insert_with(|| vec![0.; old.len()]);
                    for (w, o) in v.iter_mut().zip(old) {
                        *w += o * (1. - f);
                    }
                }
            }
        }
        for layer in &self.layers {
            let mix = self
                .mixes
                .iter()
                .find(|(id, _)| *id == layer.animation)
                .map(|(_, mix)| mix);
            let f = mix.map_or(1., |m| m.weight.clamp(0., 1.));
            let first = mix
                .filter(|m| m.additive)
                .map(|_| offsets(Track { time: 0., ..*layer }));
            for (node, ws) in offsets(*layer) {
                if mix
                    .and_then(|m| m.mask.as_ref())
                    .is_some_and(|mask| !mask.get(node).copied().unwrap_or(false))
                {
                    continue;
                }
                let v = state.entry(node).or_insert_with(|| vec![0.; ws.len()]);
                for (i, w) in v.iter_mut().enumerate() {
                    *w += f * (ws[i] - first.as_ref().map_or(*w, |a| a[&node][i]));
                }
            }
        }
        // Only drop zero deltas after cross-fades and layers. An additive layer
        // can subtract its first key even when current sample equals rest.
        state.retain(|_, weights| weights.iter().any(|&w| w != 0.));
        state
    }

    /// The local transform of every node: the file's, then the animations' (blended while fading).
    pub(super) fn locals(&self, scene: &Scene) -> Vec<(Vec3, Quat, Vec3)> {
        let mut local = scene.rest();
        if let Some(main) = self.main {
            match self.fading {
                Some((from, elapsed)) => {
                    let mut old = local.clone();
                    scene.apply(from, &mut old);
                    scene.apply(main, &mut local);
                    let w = (elapsed / self.fade).clamp(0.0, 1.0);
                    for (l, o) in local.iter_mut().zip(&old) {
                        *l = (o.0.lerp(l.0, w), o.1.slerp(l.1, w), o.2.lerp(l.2, w));
                    }
                }
                None => scene.apply(main, &mut local),
            }
        }
        for layer in &self.layers {
            match self.mixes.iter().find(|(a, _)| *a == layer.animation) {
                None => scene.apply(*layer, &mut local),
                Some((_, mix)) => mix.apply(scene, *layer, &mut local),
            }
        }
        local
    }
}

/// How a layer mixes into what plays below it.
pub(super) struct Mix {
    /// The nodes it moves (a bone and what hangs under it); `None` = all its animation moves.
    pub(super) mask: Option<Vec<bool>>,
    /// 0 = nothing of it, 1 = all of it.
    pub(super) weight: f32,
    /// Added to what plays below: its change from its first frame (three.js `makeClipAdditive`).
    pub(super) additive: bool,
}

impl Default for Mix {
    fn default() -> Mix {
        Mix { mask: None, weight: 1.0, additive: false }
    }
}

impl Mix {
    fn apply(&self, scene: &Scene, track: Track, local: &mut [(Vec3, Quat, Vec3)]) {
        let w = self.weight.clamp(0.0, 1.0);
        let keep = |i: usize| self.mask.as_ref().is_none_or(|m| m.get(i).copied().unwrap_or(false));
        // ponytail: whole-scene copies per layer and frame; sample only the layer's channels if
        // scenes with thousands of nodes and several layers show it.
        if self.additive {
            let mut first = scene.rest();
            scene.apply(Track { time: 0.0, looped: false, ..track }, &mut first);
            let mut now = first.clone();
            scene.apply(track, &mut now);
            for (i, l) in local.iter_mut().enumerate().filter(|(i, _)| keep(*i)) {
                let (f, n) = (first[i], now[i]);
                let turn = Quat::IDENTITY.slerp(f.1.inverse() * n.1, w);
                *l = (l.0 + (n.0 - f.0) * w, (l.1 * turn).normalize(), l.2 + (n.2 - f.2) * w);
            }
        } else {
            let mut now = local.to_vec();
            scene.apply(track, &mut now);
            for (i, l) in local.iter_mut().enumerate().filter(|(i, _)| keep(*i)) {
                let n = now[i];
                *l = (l.0.lerp(n.0, w), l.1.slerp(n.1, w), l.2.lerp(n.2, w));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DRAGON: &[u8] = include_bytes!("../../examples/model3d/assets/dragon.glb");

    /// The dragon flying idle, a punch layered on top as `mix` says, at 0.4 s into both.
    fn posed(scene: &Scene, mix: Option<Mix>) -> Vec<(Vec3, Quat, Vec3)> {
        let punch = scene.animation_named("CharacterArmature|Punch").unwrap();
        let idle = scene.animation_named("CharacterArmature|Flying_Idle").unwrap();
        let mut p = Player::new(Some(scene));
        p.play(idle);
        p.fade_now();
        p.add_layer(punch);
        if let Some(mix) = mix {
            *p.mix(punch) = mix;
        }
        p.advance(scene, 0.4);
        p.locals(scene)
    }

    fn same(a: (Vec3, Quat, Vec3), b: (Vec3, Quat, Vec3)) -> bool {
        a.0.abs_diff_eq(b.0, 1e-4) && (a.1.dot(b.1).abs() > 1.0 - 1e-5) && a.2.abs_diff_eq(b.2, 1e-4)
    }

    fn idle_only(scene: &Scene) -> Vec<(Vec3, Quat, Vec3)> {
        posed(scene, Some(Mix { weight: 0.0, ..Mix::default() }))
    }

    #[test]
    fn a_masked_layer_moves_its_bones_and_leaves_the_rest_to_the_main_animation() {
        let scene = Scene::load(DRAGON).unwrap();
        let (idle, full) = (idle_only(&scene), posed(&scene, None));
        let moved: Vec<usize> = (0..idle.len()).filter(|&i| !same(idle[i], full[i])).collect();
        assert!(moved.len() > 2, "the punch moves bones over the idle");
        // An arm: a moved bone with a parent, so the mask is part of the body.
        let arm = *moved.iter().find(|&&i| scene.nodes[i].parent.is_some() && scene.nodes[i].name.contains("Arm")).expect("an arm moves");
        let mask = scene.hidden_by(|n| n == arm);
        let masked = posed(&scene, Some(Mix { mask: Some(mask.clone()), ..Mix::default() }));
        for i in 0..idle.len() {
            let want = if mask[i] { full[i] } else { idle[i] };
            assert!(same(masked[i], want), "node {} ({}) under the mask: {}", i, scene.nodes[i].name, mask[i]);
        }
        assert!(moved.iter().any(|&i| !mask[i]), "bones outside the mask stay on the idle");
    }

    #[test]
    fn a_layer_at_half_weight_lands_halfway() {
        let scene = Scene::load(DRAGON).unwrap();
        let (idle, full) = (idle_only(&scene), posed(&scene, None));
        let half = posed(&scene, Some(Mix { weight: 0.5, ..Mix::default() }));
        for i in 0..idle.len() {
            let want = (idle[i].0.lerp(full[i].0, 0.5), idle[i].1.slerp(full[i].1, 0.5), idle[i].2.lerp(full[i].2, 0.5));
            assert!(same(half[i], want), "node {i}");
        }
    }

    #[test]
    fn an_additive_layer_adds_its_change_from_its_first_frame() {
        let scene = Scene::load(DRAGON).unwrap();
        let punch = scene.animation_named("CharacterArmature|Punch").unwrap();
        let idle = idle_only(&scene);
        let added = posed(&scene, Some(Mix { additive: true, ..Mix::default() }));
        let (mut first, mut now) = (scene.rest(), scene.rest());
        scene.apply(Track { animation: punch, time: 0.0, looped: false }, &mut first);
        scene.apply(Track { animation: punch, time: 0.4, looped: true }, &mut now);
        let mut changed = 0;
        for i in 0..idle.len() {
            let want = (idle[i].0 + now[i].0 - first[i].0, idle[i].1 * (first[i].1.inverse() * now[i].1), idle[i].2 + now[i].2 - first[i].2);
            assert!(same(added[i], want), "node {i}");
            changed += !same(added[i], idle[i]) as usize;
        }
        assert!(changed > 2, "the punch's change shows over the idle");
        // At its first frame an additive layer changes nothing.
        let scene2 = Scene::load(DRAGON).unwrap();
        let mut p = Player::new(Some(&scene2));
        p.play(scene2.animation_named("CharacterArmature|Flying_Idle").unwrap());
        p.fade_now();
        let base = p.locals(&scene2);
        p.add_layer(punch);
        p.mix(punch).additive = true;
        assert!(p.locals(&scene2).iter().zip(&base).all(|(a, b)| same(*a, *b)));
    }
}

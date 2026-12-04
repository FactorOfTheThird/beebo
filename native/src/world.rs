// The bee, her garden, effects and menu. Logical px (CSS-like), y down; port of the old index.html.
use crate::art::{self, Art, lin};
use crate::gfx::Vertex;
use glam::{Mat4, Vec2, Vec3};
use std::cell::Cell;
use std::f32::consts::PI;

const SIZE: f32 = 110.0;      // px per model unit
const SPEED: f32 = 140.0;     // px/s cruise
const PS: f32 = 4.0;          // screen px per art px (flowers, grass)
const FLOWER_H: f32 = 11.0 * PS;
const MAX_FLOWERS: usize = 30;
const GROW: f32 = 12.0;       // s for a seedling to bloom
const FULL: f32 = 12.0;       // pollen grains in a fresh flower
const LOAD: usize = 12;       // grains a bee can carry: one full flower
const COAT: f32 = 0.75;       // share of her coat covered at a full load
const REFILL: f32 = 20.0;     // s per grain regrown
const HOP: f32 = 0.35;        // s from flower to her
const RUB: f32 = 0.3;         // s per grain rubbed off while she pollinates
const ANGRY_SPEED: f32 = 1800.0;
const POUT: f32 = 20.0;       // s of sulking after being slung around
const TOSS: f32 = 100.0;      // let go this far above the grass = flower's gone
const Z: f32 = 200.0;         // her depth layer
const PX: f32 = 1.0 / 16.0;   // one texture pixel in model units
const ATLAS_W: f32 = 260.0;   // 4 faces of 64 + a white strip
const PETALS: [(u32, u32); 6] = [(0xe3262e, 0xffd83d), (0xffd83d, 0xe08a00), (0x4a7bff, 0xffffff), (0xb45cff, 0xffd83d), (0xff8ad8, 0xffd83d), (0xf4f4f4, 0xffd83d)];
const GREENS: [u32; 3] = [0x3f9b2c, 0x5cc23a, 0x4fae33];
const POLLEN: [u32; 3] = [0xffd83d, 0xffd83d, 0xe0a020];

thread_local!(static SEED: Cell<u64> = Cell::new(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos() as u64 | 1));
pub fn rnd() -> f32 {
    SEED.with(|s| { let mut x = s.get(); x ^= x << 13; x ^= x >> 7; x ^= x << 17; s.set(x); (x >> 40) as f32 / (1u64 << 24) as f32 })
}
fn pick<T: Copy>(v: &[T]) -> T { v[(rnd() * v.len() as f32) as usize % v.len()] }
fn ease(k: f32, dt: f32) -> f32 { 1.0 - (-k * dt).exp() }
fn sign(x: f32) -> f32 { if x > 0.0 { 1.0 } else if x < 0.0 { -1.0 } else { 0.0 } }
fn or(a: f32, b: f32) -> f32 { if a != 0.0 { a } else { b } } // JS `a || b` for numbers
fn set_len(v: Vec2, l: f32) -> Vec2 { if v.length() == 0.0 { v } else { v.normalize() * l } }
fn ease_out(u: f32) -> f32 { 1.0 - (1.0 - u.clamp(0.0, 1.0)).powf(2.2) }
fn lerp(a: f32, b: f32, k: f32) -> f32 { a + (b - a) * k }

// ---------------- model ----------------
struct Node { local: Mat4, children: Vec<usize>, tris: Vec<(Vec3, Vec3, [f32; 2])>, name: String }

pub struct Model {
    nodes: Vec<Node>,
    roots: Vec<usize>,
    base: Mat4,
    half_h: f32,
    wings: Vec<(usize, f32)>,
    legs: Vec<usize>,
    antennae: Vec<(usize, f32)>,
    torso: usize,
    poses: [(f32, f32); 3], // lying down: (body roll, how high her center sits above the grass in px)
    coat: Vec<([Vec3; 4], Vec3, Vec3)>, // torso-local speck quads (corners, normal, colour), shuffled
    props: Vec<(Mat4, Vec3)>,           // torso-local cubes: glasses + book
}

fn walk(nodes: &[Node], i: usize, m: Mat4, f: &mut dyn FnMut(usize, Mat4)) {
    let w = m * nodes[i].local;
    f(i, w);
    for &c in &nodes[i].children { walk(nodes, c, w, f) }
}

impl Model {
    pub fn load() -> Model {
        let g = gltf::Gltf::from_slice(include_bytes!("../../minecraft-bee.glb")).unwrap();
        let blob = g.blob.clone();
        let mut nodes: Vec<Node> = g.document.nodes().map(|n| {
            let mut tris = vec![];
            if let Some(mesh) = n.mesh() {
                for p in mesh.primitives() {
                    let r = p.reader(|_| blob.as_deref());
                    let pos: Vec<Vec3> = r.read_positions().unwrap().map(Vec3::from).collect();
                    let nor: Vec<Vec3> = r.read_normals().unwrap().map(Vec3::from).collect();
                    let uv: Vec<[f32; 2]> = r.read_tex_coords(0).unwrap().into_f32().collect();
                    for i in r.read_indices().unwrap().into_u32() { let i = i as usize; tris.push((pos[i], nor[i], uv[i])) }
                }
            }
            Node { local: Mat4::from_cols_array_2d(&n.transform().matrix()), children: n.children().map(|c| c.index()).collect(), tris, name: n.name().unwrap_or("").into() }
        }).collect();
        let roots: Vec<usize> = g.document.scenes().next().unwrap().nodes().map(|n| n.index()).collect();
        let find = |nodes: &[Node], s: &str| -> Vec<usize> { (0..nodes.len()).filter(|&i| nodes[i].name.contains(s)).collect() };
        // bounding box of everything under node `sel` (or all), model space
        let bbox = |nodes: &[Node], sel: Option<usize>| -> (Vec3, Vec3) {
            let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
            let mut under = vec![false; nodes.len()];
            for &r in &roots {
                walk(nodes, r, Mat4::IDENTITY, &mut |i, w| {
                    let inside = sel.is_none_or(|s| s == i) || nodes.iter().enumerate().any(|(p, n)| under[p] && n.children.contains(&i));
                    under[i] = inside;
                    if inside { for t in &nodes[i].tris { let p = w.transform_point3(t.0); lo = lo.min(p); hi = hi.max(p); } }
                });
            }
            (lo, hi)
        };
        // move each wing's pivot to its inner (hinge) edge so it flaps from the body
        let mut wings = vec![];
        for w in find(&nodes, "wing") {
            let (lo, hi) = bbox(&nodes, Some(w));
            let side = sign(lo.x + hi.x);
            let hinge = if side > 0.0 { lo.x } else { hi.x };
            let dx = hinge - nodes[w].local.w_axis.x;
            nodes[w].local.w_axis.x += dx;
            let c = nodes[w].children[0];
            nodes[c].local.w_axis.x -= dx;
            wings.push((w, side));
        }
        let antennae = find(&nodes, "antenna").into_iter().map(|a| { let (lo, hi) = bbox(&nodes, Some(a)); (a, sign(lo.x + hi.x)) }).collect();
        let legs = find(&nodes, "legs");
        let (lo, hi) = bbox(&nodes, None);
        let c = (lo + hi) / 2.0;
        let base = Mat4::from_translation(-c * SIZE) * Mat4::from_scale(Vec3::splat(SIZE));
        let torso_1 = find(&nodes, "torso")[0];
        let torso = { let mut i = torso_1; while nodes[i].tris.is_empty() { i = nodes[i].children[0] } i };
        // torso box in px around her center, for the lying poses
        let (mut tlo, mut thi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        let mut torso_mesh_box = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        for &r in &roots {
            walk(&nodes, r, base, &mut |i, w| if i == torso { for t in &nodes[i].tris {
                let p = w.transform_point3(t.0); tlo = tlo.min(p); thi = thi.max(p);
                torso_mesh_box.0 = torso_mesh_box.0.min(t.0); torso_mesh_box.1 = torso_mesh_box.1.max(t.0);
            }});
        }
        let poses = [(0.0, -tlo.y), (PI / 2.0, (thi.x - tlo.x) / 2.0), (PI, thi.y)]; // tummy, side, back (legs in the air)
        let coat = make_coat(torso_mesh_box);
        Model { nodes, roots, base, half_h: hi.y - c.y, wings, legs, antennae, torso, poses, coat, props: make_props() }
    }
}

// pollen coat: specks on a box half a texture px outside the torso, in random order
fn make_coat((lo, hi): (Vec3, Vec3)) -> Vec<([Vec3; 4], Vec3, Vec3)> {
    let ts = ((hi - lo) / PX + Vec3::ONE).round();
    let size = ts * PX;
    let o = (lo + hi) / 2.0 - size / 2.0;
    let mut v = vec![];
    for axis in 0..3 {
        let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
        for s in [0.0, 1.0] {
            let mut n = Vec3::ZERO; n[axis] = s * 2.0 - 1.0;
            for i in 0..ts[a] as usize { for j in 0..ts[b] as usize {
                let corner = |di: f32, dj: f32| { let mut p = o; p[axis] += s * size[axis]; p[a] += (i as f32 + di) * PX; p[b] += (j as f32 + dj) * PX; p };
                v.push(([corner(0., 0.), corner(1., 0.), corner(1., 1.), corner(0., 1.)], n, lin(pick(&POLLEN))));
            }}
        }
    }
    for i in (1..v.len()).rev() { let j = (rnd() * (i + 1) as f32) as usize % (i + 1); v.swap(i, j) }
    v
}

// reading props, torso-local (1 texture px = PX): glasses over her eyes, an open book held under her face
fn make_props() -> Vec<(Mat4, Vec3)> {
    let (frame, cover, page, line, gold) = (lin(0x6b4426), lin(0x9b3b2e), lin(0xf3ecd6), lin(0xb8ae93), lin(0xffd83d));
    let mut v = vec![];
    let h = PX / 2.0; // glasses in half-px cubes: the face is x -7..7, eyes x ±3..7, y 6..12
    let mut g = |x: f32, y: f32, z: f32| v.push((Mat4::from_translation(Vec3::new(x, y, z) * h) * Mat4::from_scale(Vec3::splat(h)), frame));
    for sd in [1.0, -1.0] {
        for k in 0..6 { let x = 2.5 + k as f32; g(sd * x, 12.5, -11.5); g(sd * x, 5.5, -11.5); }
        for k in 0..6 { let y = 6.5 + k as f32; g(sd * 2.5, y, -11.5); g(sd * 7.5, y, -11.5); }
        for k in 0..6 { g(sd * 7.5, 11.5, -10.5 + k as f32); }
    }
    for k in 0..4 { g(-1.5 + k as f32, 11.5, -11.5); }
    for dir in [1.0f32, -1.0] { // two halves opened toward her, covers facing out
        let half = Mat4::from_translation(Vec3::new(0.0, -3.0 * PX, -10.0 * PX)) * Mat4::from_rotation_y(-dir * 0.5) * Mat4::from_scale(Vec3::splat(1.5));
        for k in 0..4 { for r in 0..4 {
            let cell = |z: f32| half * Mat4::from_translation(Vec3::new(dir * (k as f32 + 0.5), r as f32 + 0.5, z) * PX) * Mat4::from_scale(Vec3::splat(PX));
            v.push((cell(0.0), if k == 2 && r == 2 { gold } else { cover }));
            if k < 3 { v.push((cell(1.0), if r % 2 == 1 { page } else { line })); }
        }}
    }
    v
}

// ---------------- drawing ----------------
#[derive(Default)]
pub struct Draw { pub world: Vec<Vertex>, pub overlay: Vec<Vertex> }
const WHITE: [f32; 2] = [258.0 / ATLAS_W, 0.5];
fn shade(n: Vec3) -> f32 { 0.51 + 0.51 * n.normalize_or_zero().dot(Vec3::new(1.0, 2.0, 3.0).normalize()).max(0.0) }

impl Draw {
    fn vert(&mut self, p: Vec3, uv: [f32; 2], c: Vec3, a: f32) { self.world.push(Vertex { p: p.into(), uv, c: [c.x, c.y, c.z, a] }) }
    // unit cube centered at the origin, transformed; faces turned away from the camera are skipped
    fn cube(&mut self, m: Mat4, c: Vec3) {
        for axis in 0..3 { for s in [-1.0f32, 1.0] {
            let mut n = Vec3::ZERO; n[axis] = s;
            let wn = m.transform_vector3(n);
            if wn.z <= 0.0 { continue }
            let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
            let corner = |da: f32, db: f32| { let mut p = n * 0.5; p[a] = da * 0.5; p[b] = db * 0.5; m.transform_point3(p) };
            let q = [corner(-1., -1.), corner(1., -1.), corner(1., 1.), corner(-1., 1.)];
            let col = c * shade(wn);
            for i in [0, 1, 2, 0, 2, 3] { self.vert(q[i], WHITE, col, 1.0) }
        }}
    }
    fn quad(&mut self, m: Mat4, q: &[Vec3; 4], n: Vec3, c: Vec3) {
        let col = c * shade(m.transform_vector3(n));
        for i in [0, 1, 2, 0, 2, 3] { self.vert(m.transform_point3(q[i]), WHITE, col, 1.0) }
    }
    // overlay rect, screen px (y down)
    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, c: Vec3, a: f32) {
        let p = |x: f32, y: f32| Vertex { p: [x, -y, 0.0], uv: WHITE, c: [c.x, c.y, c.z, a] };
        let q = [p(x, y), p(x + w, y), p(x + w, y + h), p(x, y + h)];
        for i in [0, 1, 2, 0, 2, 3] { self.overlay.push(q[i]) }
    }
    // pixel art centered on (cx, cy), `px` screen px per art px
    fn art(&mut self, a: &Art, cx: f32, cy: f32, px: f32, alpha: f32, tint: Option<Vec3>) {
        let (x0, y0) = (cx - a.w as f32 * px / 2.0, cy - a.h as f32 * px / 2.0);
        for &(x, y, c) in &a.cells { self.rect(x0 + x as f32 * px, y0 + y as f32 * px, px, px, tint.unwrap_or(c), alpha) }
    }
    fn text(&mut self, s: &str, x: f32, y: f32, px: f32, c: Vec3, shadow: Vec3) {
        for (col, off) in [(shadow, 2.0), (c, 0.0)] {
            let mut cx = x;
            for ch in s.chars() {
                if let Some(g) = art::glyph(ch) {
                    for (gy, row) in g.iter().enumerate() { for (gx, b) in row.bytes().enumerate() {
                        if b == b'#' { self.rect(cx + gx as f32 * px + off, y + gy as f32 * px + off, px, px, col, 1.0) }
                    }}
                }
                cx += art::advance(ch) * px;
            }
        }
    }
}

// ---------------- fx: hearts, z's, notes, alerts, petals ----------------
#[derive(Clone, Copy, PartialEq)]
enum FxKind { Heart, Zz, Note(Vec3, bool), Alert, Petal(Vec3) }
struct Fx { kind: FxKind, x: f32, y: f32, dx: f32, age: f32 }

fn hsl(h: f32, s: f32, l: f32) -> Vec3 {
    let f = |n: f32| { let k = (n + h / 30.0) % 12.0; let a = s * l.min(1.0 - l); l - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0) };
    let srgb = |c: f32| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
    Vec3::new(srgb(f(0.0)), srgb(f(8.0)), srgb(f(4.0)))
}

// ---------------- garden ----------------
#[derive(Clone)]
pub struct Flower { id: u32, pub x: f32, pub c: usize, pub p: f32, pub grow: f32, busy_until: f32, phase: f32 }

#[derive(Clone, Copy, PartialEq)]
enum Mode { Roam, Stay, Rest }
#[derive(Clone, Copy, PartialEq)]
enum Act { Fly, Sit, Read, Nap }
fn act_time(a: Act) -> (f32, f32) { match a { Act::Fly => (45., 75.), Act::Sit => (30., 30.), Act::Read => (60., 90.), Act::Nap => (60., 120.) } }

struct Grain { x: f32, y: f32, x0: f32, y0: f32, age: f32, stuck: bool, ox: f32, oy: f32 }

#[derive(Clone, Copy, PartialEq)]
pub enum Ev { Unlock, Game, Flash }

#[derive(Clone, Copy)]
pub struct Win { pub x: f32, pub y: f32, pub w: f32, pub h: f32, pub max: bool, pub full: bool }

struct Bee {
    pos: Vec2, vel: Vec2, target: Vec2, hold: Vec2,
    mode: Mode, menu_open: bool, roll_t: f32, was_watching: bool, landed: f32,
    yaw: f32, blink_at: f32, side: f32, sway: f32, sleep_k: f32, was_sleeping: bool,
    next_quirk: f32, pause_until: f32, look_flip_at: f32, curious_until: f32, curious_cooldown: f32,
    visit_until: f32, visit_f: Option<u32>, near_k: f32,
    walk_until: f32, walk_off: f32, walk_dir: f32, on_win: bool, dance_until: f32, dance_k: f32,
    angry_until: f32, alert_until: f32, alert_cooldown: f32, alert_bang: bool, alert_pos: Vec2,
    activity: Act, activity_until: f32, rest_x: f32, twitch_until: f32,
    pose: usize, lie_side: f32, lie_k: f32, happy_until: f32,
    grains: Vec<Grain>, rub_t: f32, pollen_src: Option<(u32, usize)>, deliver: Option<(f32, Option<u32>)>,
    // pose for drawing
    body_y: f32, body_rx: f32, body_rz: f32, body_sy: f32, flap: f32, legs: [f32; 3], ant: [(f32, f32); 2],
    face: usize, props: bool, calm: bool,
}

pub struct World {
    pub t: f32, pub w: f32, pub h: f32,
    pub mouse: Vec2,
    pub watching: bool, pub music: bool, pub game: bool, pub sleepy: bool,
    pub fg: Option<Win>,
    pub events: Vec<Ev>,
    flowers: Vec<Flower>, next_id: u32,
    held: Option<Flower>, held_p: f32, fed: bool, held_bee: bool,
    press: Option<Vec2>, dragging: bool, grab: Vec2, menu_press: Option<usize>,
    menu_at: Vec2,
    fx: Vec<Fx>,
    grass: Vec<Vec3>,
    model: Model,
    bee: Bee,
    arts: Arts,
    flower_cells: Vec<Vec<(Vec3, Vec3)>>,
}

struct Arts { heart: Art, vein: Art, z: Art, z_shadow: Art, bang: Art, bang_shadow: Art, note1: Art, note2: Art }

const MENU_W: f32 = 252.0;
const MENU_H: f32 = 308.0;
const BUTTONS: [(&str, f32); 5] = [("Stop Here", 50.0), ("Go Lay Down", 96.0), ("Roam", 142.0), ("Pet", 188.0), ("Done", 248.0)];

fn save_path() -> std::path::PathBuf { std::path::PathBuf::from(std::env::var("APPDATA").unwrap_or(".".into())).join("beebo").join("flowers.txt") }

impl World {
    pub fn new(w: f32, h: f32) -> World {
        let model = Model::load();
        let mut flowers: Vec<Flower> = std::fs::read_to_string(save_path()).unwrap_or_default().lines().filter_map(|l| {
            let v: Vec<f32> = l.split_whitespace().filter_map(|x| x.parse().ok()).collect();
            (v.len() == 4).then(|| Flower { id: 0, x: v[0], c: v[1] as usize % PETALS.len(), p: v[2], grow: v[3], busy_until: 0.0, phase: rnd() * 6.0 })
        }).collect();
        if flowers.is_empty() {
            flowers = [0.2, 0.5, 0.8].iter().map(|k| Flower { id: 0, x: w * k, c: (rnd() * 6.0) as usize % 6, p: FULL, grow: 1.0, busy_until: 0.0, phase: rnd() * 6.0 }).collect();
        }
        for (i, f) in flowers.iter_mut().enumerate() { f.id = i as u32 + 1 }
        let next_id = flowers.len() as u32 + 1;
        let vein_rows: Vec<String> = (0..14).map(|y| (0..14).map(|x| art::VEIN_Q[if y < 7 { y } else { 13 - y }].as_bytes()[if x < 7 { x } else { 13 - x }] as char).collect()).collect();
        let vein_rows = art::outlined(&vein_rows);
        let vr: Vec<&str> = vein_rows.iter().map(|s| s.as_str()).collect();
        let col = [('#', 0x1a0000), ('r', 0xe3262e), ('w', 0xffffff)];
        let arts = Arts {
            heart: art::art(&art::HEART, &col), vein: art::art(&vr, &col),
            z: art::art(&art::Z, &[('#', 0xffffff)]), z_shadow: art::art(&art::Z, &[('#', 0x3f3f3f)]),
            bang: art::art(&art::BANG, &[('#', 0xffd83d)]), bang_shadow: art::art(&art::BANG, &[('#', 0x5a4500)]),
            note1: art::art(&art::NOTE1, &[('#', 0xffffff)]), note2: art::art(&art::NOTE2, &[('#', 0xffffff)]),
        };
        // flowers: flat sprite rows -> 1-px-thick slab of cubes, bottom-center at the origin
        let flower_cells = PETALS.iter().map(|&(p, c)| {
            let a = art::art(&art::FLOWER, &[('s', 0x3f9b2c), ('l', 0x5cc23a), ('p', p), ('c', c)]);
            a.cells.iter().map(|&(x, y, col)| (Vec3::new(x as f32 - (a.w as f32 - 1.0) / 2.0, (a.h - 1 - y) as f32 + 0.5, 0.0) * PS, col)).collect()
        }).collect();
        let bee = Bee {
            pos: Vec2::new(SIZE + rnd() * (w - 2.0 * SIZE), SIZE + rnd() * (h - 2.0 * SIZE)),
            vel: Vec2::from_angle(rnd() * 6.3) * SPEED, target: Vec2::ZERO, hold: Vec2::ZERO,
            mode: Mode::Roam, menu_open: false, roll_t: 1.0, was_watching: false, landed: 0.0,
            yaw: -PI / 2.0, blink_at: 1.0 + rnd() * 5.0, side: 1.0, sway: 0.0, sleep_k: 0.0, was_sleeping: false,
            next_quirk: 4.0 + rnd() * 12.0, pause_until: 0.0, look_flip_at: 0.0, curious_until: 0.0, curious_cooldown: 0.0,
            visit_until: 0.0, visit_f: None, near_k: 0.0,
            walk_until: 0.0, walk_off: 0.0, walk_dir: 1.0, on_win: false, dance_until: 0.0, dance_k: 0.0,
            angry_until: 0.0, alert_until: 0.0, alert_cooldown: 0.0, alert_bang: false, alert_pos: Vec2::ZERO,
            activity: Act::Fly, activity_until: 20.0 + rnd() * 40.0, rest_x: w / 2.0, twitch_until: 0.0,
            pose: 0, lie_side: 1.0, lie_k: 0.0, happy_until: 0.0,
            grains: vec![], rub_t: 0.0, pollen_src: None, deliver: None,
            body_y: 0.0, body_rx: 0.0, body_rz: 0.0, body_sy: 1.0, flap: 0.0, legs: [0.0; 3], ant: [(0.0, 0.0); 2],
            face: 0, props: false, calm: false,
        };
        let mut wd = World {
            t: 0.0, w, h, mouse: Vec2::splat(-1e4), watching: false, music: false, game: false, sleepy: false, fg: None, events: vec![],
            flowers, next_id, held: None, held_p: 0.0, fed: false, held_bee: false,
            press: None, dragging: false, grab: Vec2::ZERO, menu_press: None, menu_at: Vec2::ZERO,
            fx: vec![], grass: vec![], model, bee, arts, flower_cells,
        };
        wd.resize(w, h);
        wd.pick_target();
        wd.save();
        wd
    }

    pub fn resize(&mut self, w: f32, h: f32) {
        self.w = w; self.h = h;
        // grass: a single row of cubes along the bottom
        self.grass = (0..(w / PS).ceil() as usize + 2).map(|_| lin(pick(&GREENS))).collect();
    }

    fn save(&self) {
        let p = save_path();
        let _ = std::fs::create_dir_all(p.parent().unwrap());
        let s: String = self.flowers.iter().map(|f| format!("{} {} {} {}\n", f.x, f.c, f.p, f.grow)).collect();
        let _ = std::fs::write(p, s);
    }

    fn ground(&self) -> f32 { self.h - PS } // flower base, one px into the grass
    fn pick_target(&mut self) { self.bee.target = Vec2::new(SIZE + rnd() * (self.w - 2.0 * SIZE), SIZE + rnd() * (self.h - 2.0 * SIZE)) }
    fn free(&self, f: &Flower) -> bool { f.busy_until < self.t }
    fn can_visit(&self, f: &Flower) -> bool { f.grow >= 1.0 && f.p >= FULL * 0.75 && self.free(f) }
    fn free_spot(&self, x: f32) -> bool { x >= 20.0 && x <= self.w - 20.0 && !self.flowers.iter().any(|f| (f.x - x).abs() < 18.0) }
    fn fi(&self, id: u32) -> Option<usize> { self.flowers.iter().position(|f| f.id == id) }
    fn flower_at(&self) -> Option<usize> {
        let g = self.ground();
        self.flowers.iter().rposition(|f| (self.mouse.x - f.x).abs() < 16.0 && self.mouse.y < g && self.mouse.y > g - FLOWER_H * f.grow)
    }
    fn seed(&mut self, x: f32, c: usize) {
        if self.flowers.len() >= MAX_FLOWERS { return }
        // occasional sport: without it, inheriting a parent's colour drifts the garden to one colour for good
        let c = if rnd() < 0.2 { (rnd() * PETALS.len() as f32) as usize % PETALS.len() } else { c };
        self.flowers.push(Flower { id: self.next_id, x, c, p: 0.0, grow: 0.0, busy_until: 0.0, phase: rnd() * 6.0 });
        self.next_id += 1;
        self.save();
    }
    fn sprout(&mut self, by: usize, c2: usize) { // seedling a little to the side of flower `by`, colour from either parent
        let (bx, bc) = (self.flowers[by].x, self.flowers[by].c);
        for _ in 0..6 {
            let x = bx + if rnd() < 0.5 { -1.0 } else { 1.0 } * (24.0 + rnd() * 60.0);
            if self.free_spot(x) { return self.seed(x, if rnd() < 0.5 { bc } else { c2 }) }
        }
    }
    fn fx(&mut self, kind: FxKind, x: f32, y: f32) { self.fx.push(Fx { kind, x, y, dx: (rnd() - 0.5) * 80.0, age: 0.0 }) }
    fn heart_burst(&mut self, n: usize) {
        for k in 0..n {
            let (x, y) = (self.bee.pos.x + (rnd() - 0.5) * SIZE * 0.6, self.bee.pos.y - SIZE * 0.2);
            self.fx.push(Fx { kind: FxKind::Heart, x, y, dx: (rnd() - 0.5) * 80.0, age: -(k as f32) * 0.11 });
        }
    }
    // delight: a happy loop, or just happy eyes when she's lying in bed (eyes stay shut if asleep)
    fn cheer(&mut self) {
        if self.bee.mode == Mode::Rest { self.bee.happy_until = self.t + 2.0 } else { self.bee.roll_t = 0.0 }
    }
    fn pick_lie(&mut self) {
        self.bee.rest_x = SIZE + rnd() * (self.w - 2.0 * SIZE);
        self.bee.pose = (rnd() * 3.0) as usize % 3;
        self.bee.lie_side = if rnd() < 0.5 { -1.0 } else { 1.0 };
    }
    fn over_bee(&self, r: f32) -> bool { self.mouse.distance(Vec2::new(self.bee.pos.x, self.bee.pos.y - self.bee.body_y)) < r }
    fn pouting(&self) -> bool { self.t < self.bee.angry_until && !self.dragged() }
    fn dragged(&self) -> bool { self.dragging && self.press.is_some() }
    // active window she can stand on: not maximized/fullscreen, wide enough, top edge on screen with headroom
    fn perch_win(&self) -> Option<Win> {
        self.fg.filter(|f| !f.max && !f.full && f.w > 250.0 && f.y > SIZE && f.y < self.h - 60.0 && f.x + f.w > 80.0 && f.x < self.w - 80.0)
    }

    // ---- menu ----
    fn open_menu(&mut self) {
        let b = &mut self.bee;
        b.menu_open = true; b.hold = b.pos;
        b.side = if b.pos.x + SIZE * 0.7 + MENU_W < self.w { 1.0 } else { -1.0 }; // look toward the menu
        let x = if b.side > 0.0 { b.pos.x + SIZE * 0.7 } else { b.pos.x - SIZE * 0.7 - MENU_W };
        self.menu_at = Vec2::new(x, (b.pos.y - MENU_H / 2.0).clamp(8.0, self.h - MENU_H - 8.0));
    }
    fn close_menu(&mut self) { self.bee.menu_open = false }
    pub fn over_menu(&self) -> bool {
        let m = self.mouse - self.menu_at;
        self.bee.menu_open && m.x >= 0.0 && m.y >= 0.0 && m.x <= MENU_W && m.y <= MENU_H
    }
    fn menu_button(&self) -> Option<usize> {
        if !self.over_menu() { return None }
        let m = self.mouse - self.menu_at;
        BUTTONS.iter().position(|&(_, by)| m.x >= 16.0 && m.x < 236.0 && m.y >= by && m.y < by + 40.0)
    }
    fn action(&mut self, a: usize) {
        let t = self.t;
        match a {
            3 => { // pet
                if self.bee.roll_t >= 1.0 { self.cheer(); self.heart_burst(7); }
                return;
            }
            0 => { self.bee.mode = Mode::Stay; self.bee.hold = self.bee.pos; }
            1 => { self.bee.mode = Mode::Rest; self.pick_lie(); }
            2 => {
                self.bee.mode = Mode::Roam; self.pick_target(); self.bee.curious_cooldown = t + 8.0;
                self.bee.activity = Act::Fly; self.bee.activity_until = t + 60.0 + rnd() * 60.0;
            }
            _ => {}
        }
        self.close_menu();
    }

    // ---- pointer: click the bee = her menu, drag her = move her, pull a flower = feed her ----
    pub fn clickable(&self) -> bool { self.press.is_some() || self.held.is_some() || self.over_bee(SIZE * 0.4) || self.flower_at().is_some() || self.over_menu() }
    pub fn cursor(&self) -> u8 { // 0 arrow, 1 hand, 2 no
        if self.press.is_some() || self.held.is_some() { 1 }
        else if self.over_bee(SIZE * 0.4) { if self.pouting() { 2 } else { 1 } }
        else if self.flower_at().is_some() || self.menu_button().is_some() { 1 } else { 0 }
    }
    pub fn pointer_down(&mut self) {
        if self.over_menu() { self.menu_press = self.menu_button(); return }
        if !self.over_bee(SIZE * 0.4) {
            if let Some(i) = self.flower_at() { // pick a flower
                let f = self.flowers.remove(i);
                self.held_p = f.p; self.held = Some(f); self.fed = false;
                self.held_bee = !self.pouting() && self.bee.mode != Mode::Rest; // she only comes if she's up and not sulking
                self.close_menu(); self.save();
            }
            return;
        }
        if self.pouting() { let away = set_len(self.bee.pos - self.mouse, 700.0); self.bee.vel += away; return } // won't be touched
        self.press = Some(self.mouse); self.grab = self.mouse - self.bee.pos;
    }
    pub fn pointer_up(&mut self) {
        if let Some(a) = self.menu_press.take() { if self.menu_button() == Some(a) { self.action(a) } return }
        if let Some(mut f) = self.held.take() { // back into the grass where you let go, or gone if let go high up
            if self.mouse.y < self.ground() - TOSS {
                for k in 0..8 {
                    let (p, c) = PETALS[f.c];
                    let (x, y) = (self.mouse.x + (rnd() - 0.5) * 20.0, self.mouse.y - FLOWER_H * 0.75);
                    self.fx.push(Fx { kind: FxKind::Petal(lin(if k % 3 != 0 { p } else { c })), x, y, dx: (rnd() - 0.5) * 120.0, age: 0.0 });
                }
            } else {
                f.x = self.mouse.x.clamp(20.0, self.w - 20.0); f.p = self.held_p; f.busy_until = 0.0;
                self.flowers.push(f); self.save();
            }
            if self.held_bee { self.pick_target() } // forget it right away
            self.held_bee = false;
            return;
        }
        if self.press.is_none() { return }
        if self.dragging { self.release() }
        else if self.bee.menu_open { self.close_menu() }
        else { self.open_menu() }
        self.press = None; self.dragging = false;
    }
    fn release(&mut self) { // glide a bit with the throw, then carry on with whatever she was doing
        let t = self.t;
        let (w, h) = (self.w, self.h);
        let b = &mut self.bee;
        if b.vel.length() > ANGRY_SPEED || t < b.angry_until { b.angry_until = t + POUT } // roughed up: sulk
        if b.mode == Mode::Rest { b.mode = Mode::Roam } // dragged out of bed: up for good
        b.hold = (b.pos + b.vel * 0.25).clamp(Vec2::splat(SIZE / 2.0), Vec2::new(w - SIZE / 2.0, h - SIZE / 2.0));
        b.vel = b.vel.clamp_length_max(SPEED * 3.0); // don't sail off screen
        b.curious_cooldown = t + 8.0; // your cursor is right on her: don't stare at it
        if b.mode == Mode::Roam { b.activity = Act::Fly; b.activity_until = t + 30.0; self.pick_target(); } // disturbed: up and about
    }

    // where to take her pollen: another flower (sprouts beside it) or a bare patch of grass (sprouts there)
    fn pick_delivery(&mut self) -> (f32, Option<u32>) {
        let src = self.bee.pollen_src.map(|p| p.0);
        let others: Vec<usize> = (0..self.flowers.len()).filter(|&i| { let f = &self.flowers[i]; f.grow >= 1.0 && Some(f.id) != src && self.free(f) }).collect();
        let t = self.t;
        let pick_one = |s: &mut Self| { let i = pick(&others); s.flowers[i].busy_until = t + 20.0; (s.flowers[i].x, Some(s.flowers[i].id)) };
        if !others.is_empty() && (rnd() < 0.6 || self.flowers.len() >= MAX_FLOWERS) { return pick_one(self) }
        for _ in 0..10 { let x = 30.0 + rnd() * (self.w - 60.0); if self.free_spot(x) { return (x, None) } }
        if !others.is_empty() { pick_one(self) } else { (self.w / 2.0, None) }
    }

    // calm = everyone asleep and nothing in hand: the app can drop to ~10 fps
    pub fn calm(&self) -> bool { self.held.is_none() && self.press.is_none() && self.bee.calm }

    pub fn step(&mut self, dt: f32) {
        self.t += dt;
        let t = self.t;
        if let Some(p) = self.press { if !self.dragging && self.mouse.distance(p) > 5.0 { self.dragging = true; self.close_menu(); } }
        let evs = std::mem::take(&mut self.events);
        self.step_bee(dt, &evs);

        let mut save = false;
        for f in &mut self.flowers {
            f.p = (f.p + dt / REFILL).min(FULL);
            if f.grow < 1.0 { f.grow = (f.grow + dt / GROW).min(1.0); if f.grow == 1.0 { save = true } }
        }
        if save { self.save() }
        for f in &mut self.fx { f.age += dt }
        self.fx.retain(|f| f.age < match f.kind { FxKind::Heart => 1.2, FxKind::Zz => 2.4, FxKind::Note(..) => 1.8, FxKind::Alert => 1.1, FxKind::Petal(_) => 0.9 });
        let _ = t;
    }

    fn step_bee(&mut self, dt: f32, evs: &[Ev]) {
        let t = self.t;
        let (w, h) = (self.w, self.h);
        let drag = self.dragged();
        let pouty = self.pouting();
        let holding = self.held.is_some() && self.held_bee;
        let watching = self.watching;

        if self.bee.was_watching && !watching && self.bee.mode == Mode::Roam { self.pick_target() }
        self.bee.was_watching = watching;
        {
            let b = &self.bee;
            if b.mode == Mode::Roam && t > b.activity_until && b.deliver.is_none() && t > b.visit_until && b.grains.is_empty() {
                if b.activity == Act::Fly {
                    let r = rnd();
                    self.bee.activity = if r < 0.35 { Act::Sit } else if r < 0.7 { Act::Read } else { Act::Nap };
                    self.pick_lie();
                } else { self.bee.activity = Act::Fly }
                let (a, x) = act_time(self.bee.activity);
                self.bee.activity_until = t + a + rnd() * x;
            }
        }
        let b = &self.bee;
        let lounging = b.mode == Mode::Roam && b.activity != Act::Fly && b.deliver.is_none();
        let resting = b.mode == Mode::Rest; // told to lie down: stays put until dragged off or another button
        let lie_mode = resting || (lounging && b.activity == Act::Nap && !watching); // lie down on her grass spot
        let sleeping = (self.sleepy || (lounging && b.activity == Act::Nap) || (resting && b.landed > 0.8)) && !watching && (resting || !b.menu_open) && !drag && !holding;
        let reading = lounging && b.activity == Act::Read && !watching && !sleeping && !b.menu_open && !drag && !holding;
        if b.was_sleeping && !sleeping { self.cheer(); self.heart_burst(1); } // glad you're back
        self.bee.was_sleeping = sleeping;
        let b = &self.bee;
        let perch = (resting || !b.menu_open) && !holding && (resting || (b.mode == Mode::Roam && (watching || sleeping || lounging)));

        // ---- reactions to the PC ----
        for &ev in evs {
            let (px, py) = (self.bee.pos.x, self.bee.pos.y - SIZE * 0.45);
            if ev == Ev::Unlock { self.cheer(); self.heart_burst(5); } // welcome back
            if ev == Ev::Game { self.cheer(); self.fx(FxKind::Alert, px, py); } // ooh a game! (then sits to watch)
            if ev == Ev::Flash && !sleeping && !drag && t > self.bee.alert_cooldown { // someone wants you: go tell the cursor
                self.bee.alert_cooldown = t + 15.0;
                if watching || resting { self.fx(FxKind::Alert, px, py) } else {
                    self.bee.alert_until = t + 5.0; self.bee.alert_bang = true;
                    self.bee.alert_pos = Vec2::new((self.mouse.x + 90.0).clamp(SIZE / 2.0, w - SIZE / 2.0), (self.mouse.y - 70.0).clamp(SIZE / 2.0, h - SIZE / 2.0));
                }
            }
        }
        let b = &self.bee;
        let alerting = t < b.alert_until && !b.menu_open && !drag;
        let rolling = b.roll_t < 1.0;

        // roaming personality: notice the cursor, look around, loops, walk on your window, dance to music
        let roaming = b.mode == Mode::Roam && !b.menu_open && !perch && !drag && !alerting && !holding;
        let win = self.perch_win();
        if win.is_none() { self.bee.walk_until = 0.0 }
        if !self.music { self.bee.dance_until = 0.0 }
        let walking = roaming && t < self.bee.walk_until;
        if !walking { self.bee.on_win = false }
        let dancing = roaming && t < self.bee.dance_until;
        let visit_i = self.bee.visit_f.and_then(|id| self.fi(id));
        let visiting = roaming && !pouty && t < self.bee.visit_until && visit_i.is_some();
        if let Some((_, Some(id))) = self.bee.deliver { if self.fi(id).is_none() { self.bee.deliver = None } } // you pulled that one out
        if roaming && !pouty && !visiting && self.bee.deliver.is_none() && !self.bee.grains.is_empty() && !self.bee.grains.iter().any(|g| !g.stuck) {
            self.bee.deliver = Some(self.pick_delivery()); self.bee.walk_until = 0.0; self.bee.dance_until = 0.0;
        }
        let delivering = roaming && !pouty && self.bee.deliver.is_some();
        // flower she's after: the one in your hand, or one in the garden
        let g = self.ground();
        let sniff = if holding && !pouty { Some(Vec2::new(self.mouse.x, self.mouse.y - FLOWER_H * 0.75)) }
            else if visiting { let f = &self.flowers[visit_i.unwrap()]; Some(Vec2::new(f.x, g - FLOWER_H * 0.75)) }
            else if delivering { let (x, f) = self.bee.deliver.unwrap(); Some(Vec2::new(x, g - FLOWER_H * if f.is_some() { 0.75 } else { 0.3 })) }
            else { None };
        if roaming && !pouty && !walking && !dancing && !visiting && !delivering && t > self.bee.curious_cooldown && t > self.bee.pause_until && self.over_bee(220.0) {
            self.bee.curious_until = t + 3.0 + rnd() * 2.0; self.bee.curious_cooldown = self.bee.curious_until + 12.0; self.bee.hold = self.bee.pos;
        }
        if t < self.bee.curious_until && !self.over_bee(320.0) { self.bee.curious_until = t } // cursor wandered off: lose interest
        let curious = roaming && t < self.bee.curious_until;
        if roaming && !pouty && !curious && !walking && !dancing && !visiting && !delivering && t > self.bee.next_quirk {
            self.bee.next_quirk = t + 8.0 + rnd() * 14.0;
            let can_visit: Vec<usize> = (0..self.flowers.len()).filter(|&i| self.can_visit(&self.flowers[i])).collect();
            let mut picks = vec![0, 1]; // loop, pause
            if win.is_some() { picks.extend([2, 2]) }
            if self.music { picks.extend([3, 3, 3]) }
            if !can_visit.is_empty() { picks.extend([4, 4]) }
            let b = &mut self.bee;
            match pick(&picks) {
                0 => b.roll_t = 0.0,
                1 => { b.pause_until = t + 1.5 + rnd() * 2.5; b.look_flip_at = t + 0.6 + rnd() * 0.8; b.hold = b.pos; }
                2 => { let wn = win.unwrap(); b.walk_until = t + 15.0 + rnd() * 20.0; b.walk_off = (b.pos.x - wn.x).clamp(40.0, wn.w - 40.0); b.walk_dir = if rnd() < 0.5 { -1.0 } else { 1.0 }; }
                3 => { b.dance_until = t + 6.0 + rnd() * 5.0; b.hold = b.pos; }
                _ => { let i = pick(&can_visit); b.visit_f = Some(self.flowers[i].id); b.visit_until = t + 10.0; self.flowers[i].busy_until = t + 10.0; }
            }
            let b = &mut self.bee;
            b.next_quirk = b.next_quirk.max(b.walk_until).max(b.dance_until).max(b.visit_until) + 4.0;
        }
        let paused = roaming && t < self.bee.pause_until;
        if paused && t > self.bee.look_flip_at { self.bee.side = -self.bee.side; self.bee.look_flip_at = t + 0.8 + rnd() * 1.2; }
        if curious { self.bee.side = or(sign(self.mouse.x - self.bee.pos.x), self.bee.side) }

        let mut dist = 0.0;
        let mut arrive = true;
        let mouse = self.mouse;
        let over170 = self.over_bee(170.0);
        let mut alert_fx = None;
        {
            let b = &mut self.bee;
            if drag {
                // damped spring toward the cursor: she trails behind with a bit of weight
                let pull = mouse - self.grab - b.pos;
                b.vel = (b.vel + pull * 90.0 * dt) * (-11.0 * dt).exp();
                b.pos += b.vel * dt;
                if b.vel.length() > ANGRY_SPEED { b.angry_until = b.angry_until.max(t + 3.5) } // yanked around: annoyed
            } else if b.on_win && win.is_some() {
                // stroll along the window's top edge (and ride along if the window moves)
                let wn = win.unwrap();
                b.walk_off += b.walk_dir * 35.0 * dt;
                if b.walk_off < 40.0 { b.walk_dir = 1.0 }
                if b.walk_off > wn.w - 40.0 { b.walk_dir = -1.0 }
                if rnd() < dt / 6.0 { b.walk_dir = -b.walk_dir }
                b.walk_off = b.walk_off.clamp(40.0, wn.w - 40.0);
                b.pos = Vec2::new(wn.x + b.walk_off, wn.y - self.model.half_h * SIZE); b.vel = Vec2::new(b.walk_dir * 35.0, 0.0);
            } else {
                let fleeing = pouty && over170; // cursor too close: get away from it
                let lim = (Vec2::splat(SIZE / 2.0), Vec2::new(w - SIZE / 2.0, h - SIZE / 2.0));
                if fleeing { b.target = (b.pos + set_len(b.pos - mouse, 260.0)).clamp(lim.0, lim.1); b.hold = b.target; }
                else if let Some(s) = sniff { b.target = Vec2::new(s.x, s.y - self.model.half_h * SIZE * 0.9) } // hover just over the petals
                else if alerting { b.target = b.alert_pos }
                else if perch && lie_mode { b.target = Vec2::new(b.rest_x, h - self.model.poses[b.pose].1) } // torso resting on the grass
                else if b.menu_open || b.mode == Mode::Stay || curious || paused || dancing { b.target = b.hold }
                else if perch { b.target = Vec2::new(if watching || self.sleepy { w - SIZE * 0.7 } else { b.rest_x }, h - self.model.half_h * SIZE - if reading { 40.0 } else { 0.0 }) } // left of the clock, or her spot on the grass (a bit higher to hold the book)
                else if walking { let wn = win.unwrap(); b.target = Vec2::new(wn.x + b.walk_off, wn.y - self.model.half_h * SIZE) }
                else { arrive = false }
                let to = b.target - b.pos;
                dist = to.length();
                let speed = if fleeing { SPEED * 2.5 } else if arrive { SPEED * (dist / 150.0).min(1.0) } else { SPEED }; // slow down to arrive
                b.vel += (set_len(to, speed) - b.vel) * ease(if arrive { 3.0 } else { 1.5 }, dt);
                b.pos += b.vel * dt;
                if walking && dist < 4.0 { b.on_win = true }
                if alerting && b.alert_bang && dist < 30.0 { b.alert_bang = false; alert_fx = Some((b.pos.x, b.pos.y - SIZE * 0.45)); }
            }
        }
        if !arrive && dist < 40.0 { self.pick_target() }
        if let Some((x, y)) = alert_fx { self.fx(FxKind::Alert, x, y) }
        let near = sniff.is_some() && !drag && dist < 30.0;
        // delivering: she lingers, pollen rubs off her coat grain by grain, then a seedling sprouts
        if near && delivering { self.bee.rub_t += dt }
        if near && delivering && self.bee.rub_t > RUB {
            self.bee.rub_t = 0.0;
            if let Some(i) = self.bee.grains.iter().position(|g| g.stuck) { self.bee.grains.remove(i); }
            if self.bee.grains.is_empty() {
                let c = self.bee.pollen_src.map_or((rnd() * 6.0) as usize % 6, |p| p.1);
                let (x, f) = self.bee.deliver.unwrap();
                match f.and_then(|id| self.fi(id)) {
                    Some(i) => { self.sprout(i, c); self.flowers[i].busy_until = t; }
                    None => self.seed(x, c),
                }
                self.bee.deliver = None; self.bee.pollen_src = None;
            }
        }
        // gather: grains pop out of the flower until it's empty or she's full
        let source = if holding { self.held_p } else if visiting { self.flowers[visit_i.unwrap()].p } else { 0.0 };
        let full = self.bee.grains.len() >= LOAD;
        if near && source >= 1.0 && !full && rnd() < dt / 0.18 {
            let s = sniff.unwrap();
            self.bee.grains.push(Grain { x: s.x, y: s.y, x0: s.x, y0: s.y, age: 0.0, stuck: false, ox: (rnd() - 0.5) * SIZE * 0.6, oy: rnd() * SIZE * 0.3 });
            if holding { self.held_p -= 1.0; let h = self.held.as_ref().unwrap(); self.bee.pollen_src = Some((h.id, h.c)); }
            else { let f = &mut self.flowers[visit_i.unwrap()]; f.p -= 1.0; self.bee.pollen_src = Some((f.id, f.c)); }
        }
        if near && (full || source < 1.0) {
            if holding && !self.fed { self.fed = true; self.bee.roll_t = 0.0; self.heart_burst(4); } // fed by hand: delighted
            if visiting { self.bee.visit_until = t; self.flowers[visit_i.unwrap()].busy_until = t; self.save(); }
        }
        let over260 = self.over_bee(260.0);
        let b = &mut self.bee;
        b.near_k += ((near as u8 as f32) - b.near_k) * ease(5.0, dt);
        let sitting = ((perch && dist < 4.0) || b.on_win) && !drag && !rolling;
        b.landed += ((sitting as u8 as f32) - b.landed) * ease(if sitting { 3.0 } else { 8.0 }, dt);

        // never face the camera head-on (looks flat): always keep a three-quarter turn.
        // yaw = atan2(-dx, -dz) for a look direction (dx right, dz toward viewer)
        if !b.menu_open && !curious && !paused && b.vel.x.abs() > 25.0 { b.side = sign(b.vel.x) }
        if pouty && b.vel.x.abs() < 60.0 { b.side = or(-sign(mouse.x - b.pos.x), b.side) } // turns her nose up at you
        let facing = pouty || b.menu_open || near || rolling || drag || curious || paused || dancing || (arrive && b.vel.length() < 30.0);
        if sitting && lounging && b.activity == Act::Sit { // sitting around: watch the cursor if it's near, else look about
            if over260 { b.side = or(sign(mouse.x - b.pos.x), b.side) }
            else if t > b.look_flip_at { b.side = -b.side; b.look_flip_at = t + 3.0 + rnd() * 5.0; }
        }
        b.lie_k += ((if lie_mode && (sleeping || resting) { b.landed } else { 0.0 }) - b.lie_k) * ease(3.0, dt);
        let want = if sitting && !b.on_win {
            if lie_mode { (b.lie_side * 0.7).atan2(-1.0) }          // lying down: 3/4 toward us
            else if sleeping { 0.7f32.atan2(-1.0) }                 // dozing at the clock: 3/4 toward us, left
            else if watching { 0.4 }                                // watching: back to us
            else { (-b.side * 0.7).atan2(-1.0) }                    // sitting / reading: 3/4 toward us
        } else if facing { (-b.side * 0.7).atan2(-1.0) }
        else { (-b.side * (b.vel.x.abs() / SPEED).max(0.7)).atan2(-0.6) };
        let d = (want - b.yaw).sin().atan2((want - b.yaw).cos());
        b.yaw += d * ease(if sitting { 2.0 } else { 4.0 }, dt);
        b.calm = b.sleep_k > 0.9 && b.landed > 0.95 && !rolling && d.abs() < 0.02 && b.grains.is_empty(); // settled asleep

        if rolling { b.roll_t = (b.roll_t + dt / 0.9).min(1.0) }
        let k = b.roll_t * b.roll_t * (3.0 - 2.0 * b.roll_t); // smoothstep
        b.sway += ((if drag { (b.vel.x / 900.0).clamp(-0.7, 0.7) } else { 0.0 }) - b.sway) * ease(8.0, dt); // pulled right -> leans left
        b.body_y = (t * 3.0).sin() * 8.0 * (1.0 - b.landed) + (k * PI).sin() * 30.0; // hop up during the roll
        let pitch = -(b.vel.y / SPEED).clamp(-1.0, 1.0) * 0.35;
        b.sleep_k += ((sleeping as u8 as f32) - b.sleep_k) * ease(1.5, dt);
        let peek = if curious { ((b.pos.y - mouse.y) / 400.0).clamp(-0.3, 0.3) } else { 0.0 }; // look up/down at the cursor
        let rest_pitch = if reading { -0.25 } else if b.mode == Mode::Rest || sleeping || b.on_win || lounging { 0.0 } else { 0.2 };
        b.body_rx = lerp(pitch, rest_pitch, b.landed) - 0.3 * b.sleep_k * (1.0 - b.lie_k) + peek - 0.5 * b.near_k; // nose down into the flower
        b.body_sy = 1.0 + (t * 2.0).sin() * 0.04 * b.sleep_k; // slow breathing
        let zz = b.sleep_k > 0.6 && rnd() < dt / 1.4;
        b.dance_k += ((dancing as u8 as f32) - b.dance_k) * ease(4.0, dt);
        let beat = t * PI * 2.0; // ~120 bpm bop
        b.body_y += beat.sin().abs() * 14.0 * b.dance_k;
        b.body_rz = k * PI * 2.0 + beat.sin() * 0.25 * b.dance_k + if b.on_win { (t * 12.0).sin() * 0.06 } else { 0.0 }
            + self.model.poses[b.pose].0 * b.lie_side * b.lie_k; // dance sway / walk waddle / lying pose
        let note = dancing && rnd() < dt / 0.45;

        b.flap = (t * if drag { 60.0 } else { 40.0 - 20.0 * b.sleep_k }).sin() * 0.7 * (1.0 - b.landed);
        for n in 0..3 {
            b.legs[n] = if b.on_win { (t * 12.0 + n as f32 * PI).sin() * 0.5 } // walking steps
                else { (0.3 + (t * if drag { 12.0 } else { 4.0 } + n as f32).sin() * 0.15) * (1.0 - b.landed)
                    + if b.pose == 2 { (t * 1.5 + n as f32).sin() * 0.25 * b.lie_k } else { 0.0 } }; // belly up: lazy leg kicks
        }
        b.props = reading && b.landed > 0.6;

        // antennae: [perk (+ up), splay (+ apart), wiggle size, wiggle speed] per mood
        if t > b.twitch_until + 2.0 && rnd() < dt / 4.0 { b.twitch_until = t + 0.3 }
        let (ap, as_, aw, af) = if b.sleep_k > 0.5 { (-0.7, 0.3, 0.04, 2.0) } // droopy
            else if t < b.angry_until { (0.1, -0.35, 0.05, 40.0) }        // stiff, pulled in like horns, trembling
            else if near { (0.15, 0.15, 0.3, 16.0) }                      // busy at a flower
            else if drag { (-0.2, 0.3, 0.35, 22.0) }                      // flailing
            else if curious || alerting { (0.45, 0.05, 0.12, 9.0) }       // perked up, twitchy
            else if rolling || dancing { (0.25, 0.25, 0.3, PI * 2.0) }    // bouncing to the beat
            else if reading { (-0.2, 0.05, 0.03, 1.5) }                   // relaxed, focused
            else if t < b.twitch_until { (0.1, 0.0, 0.25, 25.0) }         // the odd flick
            else { (0.0, 0.0, 0.07, 2.0) };
        for (i, &(_, sd)) in self.model.antennae.iter().enumerate() {
            let wig = (t * af + sd * 1.7).sin() * aw;
            b.ant[i].0 += (ap + wig - b.ant[i].0) * ease(12.0, dt);
            b.ant[i].1 += (-sd * (as_ + wig * 0.5) - b.ant[i].1) * ease(12.0, dt);
        }

        if t > b.blink_at + 0.13 { b.blink_at = t + 2.0 + rnd() * 5.0 }
        b.face = if b.sleep_k > 0.5 { 1 } else if t < b.angry_until { 3 } else if rolling || dancing || b.near_k > 0.5 || t < b.happy_until { 2 } else if t > b.blink_at { 1 } else { 0 };

        // pollen grains: arc from where they popped to her spot on her coat, in HOP seconds whatever she does
        let (bx, by, side) = (b.pos.x, b.pos.y - b.body_y, b.side);
        for g in &mut b.grains {
            g.age += dt;
            let (sx, sy) = (bx + g.ox * side, by + g.oy);
            if !g.stuck {
                let k = (g.age / HOP).min(1.0);
                g.x = g.x0 + (sx - g.x0) * k; g.y = g.y0 + (sy - g.y0) * k - (k * PI).sin() * 30.0;
                if k == 1.0 { g.stuck = true } // now part of the coat
            } else { g.x = sx; g.y = sy; }
        }
        let (px, py) = (b.pos.x, b.pos.y);
        if zz { self.fx(FxKind::Zz, px + SIZE * 0.2, py - SIZE * 0.35) }
        if note { let c = hsl(rnd() * 360.0, 0.9, 0.65); let two = rnd() < 0.5; self.fx(FxKind::Note(c, two), px + (rnd() - 0.5) * SIZE * 0.5, py - SIZE * 0.4) }
    }

    // ---------------- render ----------------
    pub fn draw(&self, d: &mut Draw) {
        let t = self.t;
        // grass
        let gm = Mat4::from_translation(Vec3::new(-PS, -self.h, -50.0)) * Mat4::from_rotation_x(0.35);
        for (x, &c) in self.grass.iter().enumerate() {
            d.cube(gm * Mat4::from_translation(Vec3::new(x as f32 * PS, 0.5 * PS, 0.0)) * Mat4::from_scale(Vec3::splat(PS)), c);
        }
        // flowers
        let sway = |f: &Flower, k: f32| Mat4::from_rotation_y((t * 0.7 + f.phase).sin() * 0.6) * Mat4::from_rotation_z((t * 2.0 + f.phase).sin() * 0.09 * k);
        let g = self.ground();
        for f in &self.flowers {
            let m = Mat4::from_translation(Vec3::new(f.x, -g, -100.0)) * sway(f, 1.0) * Mat4::from_scale(Vec3::splat(f.grow.max(0.05)));
            let dim = if f.p < 1.0 { 0.6 } else { 1.0 }; // drained
            for &(p, c) in &self.flower_cells[f.c] { d.cube(m * Mat4::from_translation(p) * Mat4::from_scale(Vec3::splat(PS)), c * dim) }
        }
        if let Some(f) = &self.held { // in your hand, in front of the bee; faded when letting go would toss it
            let m = Mat4::from_translation(Vec3::new(self.mouse.x, -self.mouse.y, 1300.0)) * sway(f, 0.0);
            let dim = if self.mouse.y < g - TOSS { 0.4 } else { 1.0 };
            for &(p, c) in &self.flower_cells[f.c] { d.cube(m * Mat4::from_translation(p) * Mat4::from_scale(Vec3::splat(PS)), c * dim) }
        }
        // the bee
        let b = &self.bee;
        let md = &self.model;
        let bee = Mat4::from_translation(Vec3::new(b.pos.x, -b.pos.y, Z)) * Mat4::from_rotation_z(b.sway) * Mat4::from_rotation_y(b.yaw);
        let body = Mat4::from_translation(Vec3::new(0.0, b.body_y, 0.0)) * Mat4::from_rotation_x(b.body_rx) * Mat4::from_rotation_z(b.body_rz) * Mat4::from_scale(Vec3::new(1.0, b.body_sy, 1.0));
        let root = bee * body * md.base;
        let fu = b.face as f32 * 64.0;
        let mut torso_m = Mat4::IDENTITY;
        fn rec(md: &Model, b: &Bee, i: usize, parent: Mat4, f: &mut dyn FnMut(usize, Mat4)) {
            let mut l = md.nodes[i].local;
            if let Some(&(_, sd)) = md.wings.iter().find(|w| w.0 == i) { l *= Mat4::from_rotation_z(sd * b.flap) }
            if let Some(n) = md.legs.iter().position(|&x| x == i) { l *= Mat4::from_rotation_x(b.legs[n]) }
            if let Some(n) = md.antennae.iter().position(|a| a.0 == i) { l *= Mat4::from_rotation_x(b.ant[n].0) * Mat4::from_rotation_y(b.ant[n].1) }
            let w = parent * l;
            f(i, w);
            for &c in &md.nodes[i].children { rec(md, b, c, w, f) }
        }
        for &r in &md.roots {
            rec(md, b, r, root, &mut |i, w| {
                if i == md.torso { torso_m = w }
                for tri in &md.nodes[i].tris {
                    let n = w.transform_vector3(tri.1);
                    let uv = [(fu + tri.2[0] * 64.0) / ATLAS_W, 1.0 - tri.2[1]];
                    d.vert(w.transform_point3(tri.0), uv, Vec3::splat(shade(n)), 1.0);
                }
            });
        }
        let stuck = b.grains.iter().filter(|g| g.stuck).count();
        let specks = (stuck as f32 / LOAD as f32 * COAT * md.coat.len() as f32).round() as usize;
        for (q, n, c) in &md.coat[..specks.min(md.coat.len())] { d.quad(torso_m, q, *n, *c) }
        if b.props { for &(m, c) in &md.props { d.cube(torso_m * m, c) } }
        for g in b.grains.iter().filter(|g| !g.stuck) {
            d.cube(Mat4::from_translation(Vec3::new(g.x, -g.y, Z + 80.0)) * Mat4::from_scale(Vec3::splat(4.0)), lin(0xffd83d));
        }

        // ---- overlay: fx, anger vein, menu ----
        let a = &self.arts;
        for f in self.fx.iter().filter(|f| f.age >= 0.0) {
            let (float, dur) = match f.kind { FxKind::Heart => (true, 1.2), FxKind::Petal(_) => (true, 0.9), FxKind::Zz => (false, 2.4), FxKind::Note(..) => (false, 1.8), FxKind::Alert => (false, 1.1) };
            let u = f.age / dur;
            if f.kind == FxKind::Alert { // pop
                let hh = 41.0;
                let seg = |u0: f32, u1: f32| ease_out((u - u0) / (u1 - u0));
                let (ty, s) = if u < 0.25 { let e = seg(0.0, 0.25); (lerp(0.0, -0.4, e), lerp(0.2, 1.25, e)) }
                    else if u < 0.4 { let e = seg(0.25, 0.4); (lerp(-0.4, -0.35, e), lerp(1.25, 1.0, e)) }
                    else { (lerp(-0.35, -0.45, seg(0.4, 1.0)), 1.0) };
                let alpha = if u < 0.75 { 1.0 } else { 1.0 - seg(0.75, 1.0) };
                let (x, y) = (f.x, f.y + ty * hh);
                d.art(&a.bang_shadow, x + 2.0, y + 2.0, 4.0 * s, alpha, None);
                d.art(&a.bang, x, y, 4.0 * s, alpha, None);
                continue;
            }
            let e = ease_out(u);
            let (tx, ty, s, alpha) = if float { (f.dx * e, -110.0 * e, 0.6 + 0.4 * e, 1.0 - e) }
                else { (50.0 * e, -80.0 * e, 0.5 + 0.8 * e, if u < 0.2 { ease_out(u / 0.2) } else { 1.0 - ease_out((u - 0.2) / 0.8) }) };
            let (x, y) = (f.x + tx, f.y + ty);
            match f.kind {
                FxKind::Heart => d.art(&a.heart, x, y, 3.0 * s, alpha, None),
                FxKind::Petal(c) => d.rect(x - 4.0 * s, y - 4.0 * s, 8.0 * s, 8.0 * s, c, alpha),
                FxKind::Zz => { d.art(&a.z_shadow, x + 2.0, y + 2.0, 3.0 * s, alpha, None); d.art(&a.z, x, y, 3.0 * s, alpha, None); }
                FxKind::Note(c, two) => {
                    let art = if two { &a.note2 } else { &a.note1 };
                    d.art(art, x + 2.0, y + 2.0, 4.0 * s, alpha, Some(lin(0x3f3f3f)));
                    d.art(art, x, y, 4.0 * s, alpha, Some(c));
                }
                FxKind::Alert => {}
            }
        }
        // anime anger vein in the upper corner of her face, throbbing
        if t < b.angry_until && b.sleep_k < 0.5 {
            let ph = (t / 0.45) % 2.0;
            let k = if ph < 1.0 { ph } else { 2.0 - ph };
            let s = 0.9 + 0.3 * (0.5 - 0.5 * (k * PI).cos());
            d.art(&a.vein, b.pos.x + b.side * SIZE * 0.24, b.pos.y - b.body_y - SIZE * 0.22, 22.0 / 16.0 * s, 1.0, None);
        }
        if b.menu_open {
            let (x, y) = (self.menu_at.x, self.menu_at.y);
            d.rect(x, y, MENU_W, MENU_H, Vec3::ZERO, 0.6);
            let frame = |d: &mut Draw, x: f32, y: f32, w: f32, h: f32, c: Vec3, k: f32| {
                d.rect(x, y, w, k, c, 1.0); d.rect(x, y + h - k, w, k, c, 1.0); d.rect(x, y + k, k, h - 2.0 * k, c, 1.0); d.rect(x + w - k, y + k, k, h - 2.0 * k, c, 1.0);
            };
            frame(d, x, y, MENU_W, MENU_H, Vec3::ZERO, 2.0);
            frame(d, x + 2.0, y + 2.0, MENU_W - 4.0, MENU_H - 4.0, lin(0x555555), 2.0);
            let title = "Bee Menu";
            d.text(title, x + (MENU_W - art::text_width(title) * 2.5) / 2.0, y + 18.0, 2.5, lin(0xffffff), lin(0x3f3f3f));
            let hover = self.menu_button();
            for (i, &(label, by)) in BUTTONS.iter().enumerate() {
                let (bx, by) = (x + 16.0, y + by);
                let on = hover == Some(i);
                let (bg, hi, lo, fg) = if on { (0x7681c0, 0xa9b2ff, 0x4b5390, 0xffffa0) } else { (0x727272, 0xaaaaaa, 0x555555, 0xe0e0e0) };
                d.rect(bx, by, 220.0, 40.0, Vec3::ZERO, 1.0);
                d.rect(bx + 2.0, by + 2.0, 216.0, 36.0, lin(bg), 1.0);
                d.rect(bx + 2.0, by + 2.0, 216.0, 2.0, lin(hi), 1.0);
                d.rect(bx + 2.0, by + 2.0, 2.0, 36.0, lin(hi), 1.0);
                d.rect(bx + 2.0, by + 35.0, 216.0, 3.0, lin(lo), 1.0);
                d.rect(bx + 216.0, by + 2.0, 2.0, 36.0, lin(lo), 1.0);
                d.text(label, bx + (220.0 - art::text_width(label) * 2.0) / 2.0, by + 13.0, 2.0, lin(fg), lin(0x383838));
            }
        }
    }
}

//! Dessin lissé en mémoire pour la surimpression : formes simples, transparence comprise.
//! GDI ne lisse pas les bords ; ici chaque pixel reçoit la part exacte de la forme qui le couvre.
use std::ops::Range;

/// Image en construction : rouge, vert, bleu (déjà multipliés par l'opacité) et opacité, de 0 à 1.
pub struct Toile {
    pub w: i32,
    pub h: i32,
    px: Vec<[f32; 4]>,
}

impl Toile {
    pub fn new(w: i32, h: i32) -> Self {
        Toile { w, h, px: vec![[0.0; 4]; (w * h) as usize] }
    }

    /// Pose une couleur (0xRRGGBB) sur un pixel, avec une opacité `a`.
    pub fn poser(&mut self, x: i32, y: i32, rgb: u32, a: f32) {
        if x < 0 || y < 0 || x >= self.w || y >= self.h || a <= 0.0 {
            return;
        }
        let p = &mut self.px[(y * self.w + x) as usize];
        let c = [(rgb >> 16) & 0xFF, (rgb >> 8) & 0xFF, rgb & 0xFF];
        for (k, v) in c.iter().enumerate() {
            p[k] = *v as f32 / 255.0 * a + p[k] * (1.0 - a);
        }
        p[3] = a + p[3] * (1.0 - a);
    }

    /// Pixels à parcourir pour une forme contenue dans `r` : tous les autres resteraient inchangés.
    fn zone(&self, r: (f32, f32, f32, f32)) -> (Range<i32>, Range<i32>) {
        let bornes = |a: f32, b: f32, max: i32| (a as i32 - 1).max(0)..(b as i32 + 2).min(max);
        (bornes(r.0, r.2, self.w), bornes(r.1, r.3, self.h))
    }

    /// Remplit une forme donnée par sa distance au bord (négative à l'intérieur), contenue dans `r`.
    fn forme(&mut self, r: (f32, f32, f32, f32), rgb: u32, opacite: f32, dist: impl Fn(f32, f32) -> f32) {
        let (xs, ys) = self.zone(r);
        for y in ys {
            for x in xs.clone() {
                let d = dist(x as f32 + 0.5, y as f32 + 0.5);
                self.poser(x, y, rgb, (0.5 - d).clamp(0.0, 1.0) * opacite);
            }
        }
    }

    pub fn rect(&mut self, r: (f32, f32, f32, f32), rayon: f32, rgb: u32) {
        self.forme(r, rgb, 1.0, |x, y| dist_rect(x, y, r, rayon));
    }

    pub fn disque(&mut self, cx: f32, cy: f32, rayon: f32, rgb: u32) {
        self.forme(carre((cx, cy), rayon), rgb, 1.0, |x, y| (x - cx).hypot(y - cy) - rayon);
    }

    /// Trait à bouts ronds, d'épaisseur `ep`.
    pub fn trait_(&mut self, a: (f32, f32), b: (f32, f32), ep: f32, rgb: u32) {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let l2 = (dx * dx + dy * dy).max(1e-6);
        let e = ep / 2.0;
        let r = (a.0.min(b.0) - e, a.1.min(b.1) - e, a.0.max(b.0) + e, a.1.max(b.1) + e);
        self.forme(r, rgb, 1.0, |x, y| {
            let t = (((x - a.0) * dx + (y - a.1) * dy) / l2).clamp(0.0, 1.0);
            (x - a.0 - t * dx).hypot(y - a.1 - t * dy) - ep / 2.0
        });
    }

    /// Arc du cadran entre deux valeurs (0 à 1), bouts ronds, d'épaisseur `ep`.
    pub fn arc(&mut self, c: (f32, f32), rayon: f32, de: f32, a: f32, ep: f32, rgb: u32) {
        self.forme(carre(c, rayon + ep / 2.0), rgb, 1.0, |x, y| {
            let (dx, dy) = (x - c.0, y - c.1);
            // Loin de l'anneau, donc hors de l'arc : pas besoin du calcul d'angle, bien plus long.
            let ecart = (dx.hypot(dy) - rayon).abs() - ep / 2.0;
            if ecart > 1.0 {
                return ecart;
            }
            let v = ((dx.atan2(-dy).to_degrees() + 135.0) / 270.0).clamp(de, a);
            let (px, py) = sur_cadran(c.0, c.1, rayon, v);
            (x - px).hypot(y - py) - ep / 2.0
        });
    }

    /// Bouton de la table de mixage posé sur le cadran à la valeur `v`, avec son ombre et son trait blanc.
    /// `teintes` : bord, creux, trait, creux, bord, dans le sens de la course.
    pub fn bouton(&mut self, c: (f32, f32), rayon: f32, v: f32, teintes: [u32; 5]) {
        const LONG: f32 = 18.0; // demi-longueur, vers le centre du cadran
        const LARGE: f32 = 11.5; // demi-largeur, dans le sens de la course
        let (sin, cos) = (-135.0 + 270.0 * v).to_radians().sin_cos();
        let (bx, by) = sur_cadran(c.0, c.1, rayon, v);
        // Repère du bouton : u dans le sens de la course, r vers l'extérieur.
        let repere = |x: f32, y: f32| ((x - bx) * cos + (y - by) * sin, (x - bx) * sin - (y - by) * cos);
        let bords = (-LARGE, -LONG, LARGE, LONG);
        // Le bouton, dans n'importe quel sens, avec son ombre (décalée de 3 et floue sur 6).
        let (xs, ys) = self.zone(carre((bx, by), LARGE.hypot(LONG) + 9.0));
        for y in ys {
            for x in xs.clone() {
                let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                let (u, r) = repere(fx, fy - 3.0);
                let o = (1.0 - dist_rect(u, r, bords, 4.0) / 6.0).clamp(0.0, 1.0);
                self.poser(x, y, 0, o * o * 0.4);
                let (u, r) = repere(fx, fy);
                let plein = (0.5 - dist_rect(u, r, bords, 4.0)).clamp(0.0, 1.0);
                let t = u / LARGE;
                let fond =
                    if t < 0.0 { melange(teintes[0], teintes[1], t + 1.0) } else { melange(teintes[3], teintes[4], t) };
                self.poser(x, y, fond, plein);
                self.poser(x, y, teintes[2], plein * (1.7 - u.abs()).clamp(0.0, 1.0));
            }
        }
    }

    /// Ombre douce autour d'un rectangle arrondi (`flou` pixels), à dessiner avant lui.
    pub fn ombre(&mut self, r: (f32, f32, f32, f32), rayon: f32, flou: f32, force: f32) {
        for y in 0..self.h {
            for x in 0..self.w {
                let d = dist_rect(x as f32 + 0.5, y as f32 + 0.5, r, rayon);
                let t = (1.0 - d / flou).clamp(0.0, 1.0);
                self.poser(x, y, 0, t * t * force);
            }
        }
    }

    /// Octets bleu, vert, rouge, opacité : le format attendu par UpdateLayeredWindow.
    pub fn bgra(&self) -> Vec<u8> {
        let o = |v: f32| (v * 255.0).round().clamp(0.0, 255.0) as u8;
        self.px.iter().flat_map(|p| [o(p[2]), o(p[1]), o(p[0]), o(p[3])]).collect()
    }
}

/// Carré de centre `c` et de demi-côté `d`.
fn carre(c: (f32, f32), d: f32) -> (f32, f32, f32, f32) {
    (c.0 - d, c.1 - d, c.0 + d, c.1 + d)
}

fn melange(a: u32, b: u32, t: f32) -> u32 {
    let c = |d: u32| {
        let (x, y) = (((a >> d) & 0xFF) as f32, ((b >> d) & 0xFF) as f32);
        ((x + (y - x) * t.clamp(0.0, 1.0)).round() as u32) << d
    };
    c(16) | c(8) | c(0)
}

fn dist_rect(x: f32, y: f32, r: (f32, f32, f32, f32), rayon: f32) -> f32 {
    let qx = (x - (r.0 + r.2) / 2.0).abs() - (r.2 - r.0) / 2.0 + rayon;
    let qy = (y - (r.1 + r.3) / 2.0).abs() - (r.3 - r.1) / 2.0 + rayon;
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - rayon
}

/// Point du cadran pour une valeur de 0 à 1 : 270 degrés, de bas à gauche à bas à droite.
pub fn sur_cadran(cx: f32, cy: f32, rayon: f32, v: f32) -> (f32, f32) {
    let a = (-135.0 + 270.0 * v).to_radians();
    (cx + rayon * a.sin(), cy - rayon * a.cos())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formes_et_transparence() {
        let mut t = Toile::new(20, 20);
        t.rect((4.0, 4.0, 16.0, 16.0), 3.0, 0xFF8000);
        let b = t.bgra();
        let px = |x: usize, y: usize| &b[(y * 20 + x) * 4..(y * 20 + x) * 4 + 4];
        assert_eq!(px(10, 10), [0, 128, 255, 255]); // plein au milieu, dans l'ordre bleu, vert, rouge
        assert_eq!(px(0, 0), [0, 0, 0, 0]); // rien dehors
        assert!(px(4, 4)[3] < 255); // coin arrondi
        t.poser(-1, 50, 0, 1.0); // hors de l'image : ignoré
    }

    #[test]
    fn rail_et_bouton() {
        let mut t = Toile::new(100, 100);
        t.arc((50.0, 50.0), 40.0, 0.0, 0.5, 6.0, 0xFF0000);
        let a = |t: &Toile, x: usize, y: usize| t.bgra()[(y * 100 + x) * 4 + 3];
        assert_eq!(a(&t, 10, 50), 255); // moitié gauche remplie
        assert_eq!(a(&t, 90, 50), 0); // moitié droite vide
        t.bouton((50.0, 50.0), 40.0, 0.5, [0x111111, 0x222222, 0xFFFFFF, 0x222222, 0x111111]);
        let i = (12 * 100 + 50) * 4;
        assert_eq!(t.bgra()[i..i + 4], [255, 255, 255, 255]); // trait blanc au milieu du bouton, en haut
        assert_eq!(melange(0x000000, 0xFF8000, 0.5), 0x804000);
    }

    /// Seule une zone de l'image est parcourue pour chaque forme : rien ne doit manquer sur les bords.
    #[test]
    fn zones_sans_coupure() {
        let toute = (0.0, 0.0, 100.0, 100.0);
        let c = (50.0, 50.0);
        for i in 0..=20 {
            let v = i as f32 / 20.0;
            let (mut a, mut b) = (Toile::new(100, 100), Toile::new(100, 100));
            let p = sur_cadran(c.0, c.1, 40.0, v);
            a.disque(p.0, p.1, 7.3, 0xFF8000);
            b.forme(toute, 0xFF8000, 1.0, |x, y| (x - p.0).hypot(y - p.1) - 7.3);
            a.arc(c, 40.0, 0.0, v, 7.0, 0x336699);
            b.forme(toute, 0x336699, 1.0, |x, y| {
                let w = (((x - c.0).atan2(c.1 - y).to_degrees() + 135.0) / 270.0).clamp(0.0, v);
                let q = sur_cadran(c.0, c.1, 40.0, w);
                (x - q.0).hypot(y - q.1) - 3.5
            });
            assert!(a.bgra() == b.bgra(), "valeur {v}");
        }
    }

    #[test]
    fn cadran() {
        let (x, y) = sur_cadran(0.0, 0.0, 10.0, 0.5);
        assert!(x.abs() < 0.01 && (y + 10.0).abs() < 0.01); // 50 % en haut
        assert!(sur_cadran(0.0, 0.0, 10.0, 0.0).0 < 0.0 && sur_cadran(0.0, 0.0, 10.0, 1.0).0 > 0.0);
    }
}

//! Dessin lissé en mémoire pour la surimpression : formes simples, transparence comprise.
//! GDI ne lisse pas les bords ; ici chaque pixel reçoit la part exacte de la forme qui le couvre.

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

    /// Remplit une forme donnée par sa distance au bord (négative à l'intérieur).
    fn forme(&mut self, rgb: u32, opacite: f32, dist: impl Fn(f32, f32) -> f32) {
        for y in 0..self.h {
            for x in 0..self.w {
                let d = dist(x as f32 + 0.5, y as f32 + 0.5);
                self.poser(x, y, rgb, (0.5 - d).clamp(0.0, 1.0) * opacite);
            }
        }
    }

    pub fn rect(&mut self, r: (f32, f32, f32, f32), rayon: f32, rgb: u32) {
        self.forme(rgb, 1.0, |x, y| dist_rect(x, y, r, rayon));
    }

    pub fn disque(&mut self, cx: f32, cy: f32, rayon: f32, rgb: u32) {
        self.forme(rgb, 1.0, |x, y| (x - cx).hypot(y - cy) - rayon);
    }

    /// Trait à bouts ronds, d'épaisseur `ep`.
    pub fn trait_(&mut self, a: (f32, f32), b: (f32, f32), ep: f32, rgb: u32) {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let l2 = (dx * dx + dy * dy).max(1e-6);
        self.forme(rgb, 1.0, |x, y| {
            let t = (((x - a.0) * dx + (y - a.1) * dy) / l2).clamp(0.0, 1.0);
            (x - a.0 - t * dx).hypot(y - a.1 - t * dy) - ep / 2.0
        });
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
    fn cadran() {
        let (x, y) = sur_cadran(0.0, 0.0, 10.0, 0.5);
        assert!(x.abs() < 0.01 && (y + 10.0).abs() < 0.01); // 50 % en haut
        assert!(sur_cadran(0.0, 0.0, 10.0, 0.0).0 < 0.0 && sur_cadran(0.0, 0.0, 10.0, 1.0).0 > 0.0);
    }
}

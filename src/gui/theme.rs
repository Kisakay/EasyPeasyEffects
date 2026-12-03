//! Couleurs de marque gardées là où elles portent un sens : VU-mètres,
//! activité des effets, bypass, erreurs. Tout le reste (fenêtre, cartes,
//! menus, texte) suit le thème COSMIC du système, clair ou sombre.

use cosmic::iced::Color;

const fn hex(rgb: u32) -> Color {
    Color::from_rgb8((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

/// Texte posé sur un aplat de couleur de marque.
pub const ON_ACCENT: Color = hex(0x14262A);
/// Vert d'eau de l'icône : effet actif, micro relié.
pub const MINT: Color = hex(0x6FE3C1);
/// Bleu de la voix (probabilité RNNoise, gain ajouté).
pub const VOICE: Color = hex(0x8CCBFF);
/// Orange de la réduction de gain (porte, compresseur, limiteur).
pub const REDUCE: Color = hex(0xFFB86B);
pub const BYPASS: Color = hex(0xFFE07A);
pub const ERROR: Color = hex(0xFF5C7A);
pub const METER_BG: Color = hex(0x15161F);
pub const METER_LOW: Color = hex(0x7FE0A6);
pub const METER_MID: Color = hex(0xFFD86B);
pub const METER_HIGH: Color = hex(0xFF6B8B);

/// Couleur assombrie (effet désactivé, bypass).
pub fn dim(c: Color) -> Color {
    Color { a: 0.35, ..c }
}

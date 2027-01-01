//! System fonts for characters the bundled font lacks: Chinese, Japanese and Korean names
//! above all, but also Arabic, Hebrew, Thai, Indic scripts and emoji. Bundling a font for all
//! of them would add 15–20 MB to every install, while every Windows and most Linux desktops
//! already have one.
//!
//! Nothing is looked up or read until a name needs it: the font folders are searched the first
//! time a character is missing from the bundled font, and a font file is read the first time a
//! character that it may cover shows up. Both are kept for the life of the process. In a game,
//! `ingame-overlay` renders on its IPC thread when the content changes, never per frame, so this
//! does not stall a frame.

#[cfg(not(windows))]
use std::path::Path;
use std::path::PathBuf;
use std::sync::OnceLock;

use skrifa::{FontRef, MetadataProvider};

/// A font file that may hold glyphs the bundled font lacks.
pub struct Candidate {
    pub path: PathBuf,
    /// Face inside a `.ttc` collection; 0 for a single font.
    pub index: u32,
    /// The characters worth looking for in this font, so that a large file is only read for
    /// text it can help with.
    pub covers: fn(char) -> bool,
}

/// An ordered list of fallback fonts, read lazily; the first font that has a glyph wins.
pub struct Fallbacks {
    lookup: fn() -> Vec<Candidate>,
    fonts: OnceLock<Vec<Font>>,
}

struct Font {
    candidate: Candidate,
    data: OnceLock<Option<Vec<u8>>>,
}

impl Fallbacks {
    /// Fonts that `lookup` names the first time a character needs one.
    pub const fn new(lookup: fn() -> Vec<Candidate>) -> Self {
        Self {
            lookup,
            fonts: OnceLock::new(),
        }
    }

    /// The fonts of this system.
    pub fn system() -> &'static Self {
        static SYSTEM: Fallbacks = Fallbacks::new(system_candidates);
        &SYSTEM
    }

    fn fonts(&self) -> &[Font] {
        self.fonts.get_or_init(|| {
            (self.lookup)()
                .into_iter()
                .map(|candidate| Font {
                    candidate,
                    data: OnceLock::new(),
                })
                .collect()
        })
    }

    /// The first font with a glyph for `c`, with its position in the list.
    pub(super) fn find(&self, c: char) -> Option<(usize, FontRef<'_>)> {
        self.fonts()
            .iter()
            .enumerate()
            .filter(|(_, font)| (font.candidate.covers)(c))
            .filter_map(|(i, font)| Some((i, font.open()?)))
            .find(|(_, font)| font.charmap().map(c).is_some())
    }
}

impl Font {
    fn open(&self) -> Option<FontRef<'_>> {
        let data = self.data.get_or_init(|| read(&self.candidate)).as_deref()?;
        FontRef::from_index(data, self.candidate.index).ok()
    }
}

/// The file's bytes if it is a usable font. Most listed files do not exist on a given system,
/// and a broken one is skipped the same way: the next font is tried, and a character no font
/// covers keeps showing the bundled font's box, as before.
fn read(candidate: &Candidate) -> Option<Vec<u8>> {
    let data = std::fs::read(&candidate.path).ok()?;
    FontRef::from_index(&data, candidate.index).ok()?;
    Some(data)
}

/// Chinese, Japanese and Korean: ideographs, kana, Hangul and their punctuation and
/// full-width forms.
pub fn cjk(c: char) -> bool {
    matches!(
        c,
        '\u{1100}'..='\u{11FF}'
            | '\u{2E80}'..='\u{9FFF}'
            | '\u{A960}'..='\u{A97F}'
            | '\u{AC00}'..='\u{D7FF}'
            | '\u{F900}'..='\u{FAFF}'
            | '\u{FE30}'..='\u{FE4F}'
            | '\u{FF00}'..='\u{FFEF}'
            | '\u{20000}'..='\u{3FFFF}'
    )
}

/// Emoji and pictographic symbols.
pub fn emoji(c: char) -> bool {
    matches!(
        c,
        '\u{2190}'..='\u{21FF}'
            | '\u{2300}'..='\u{23FF}'
            | '\u{2460}'..='\u{27BF}'
            | '\u{2900}'..='\u{297F}'
            | '\u{2B00}'..='\u{2BFF}'
            | '\u{1F000}'..='\u{1FAFF}'
    )
}

/// Every other script (Arabic, Hebrew, Thai, Devanagari, Armenian, Georgian, …).
pub fn other(c: char) -> bool {
    !cjk(c) && !emoji(c)
}

/// Emoji and every other script, for fonts that have both.
pub fn not_cjk(c: char) -> bool {
    !cjk(c)
}

/// One font to look for: file name, face in a collection, what it is for.
type Wanted = (&'static str, u32, fn(char) -> bool);

/// Fonts that come with Windows, in `%WINDIR%\Fonts`. Simplified Chinese first, as the
/// reporters of missing names wrote Chinese; each of these also has the other CJK ideographs.
#[cfg(windows)]
const WANTED: &[Wanted] = &[
    ("msyh.ttc", 0, cjk),         // Microsoft YaHei
    ("msjh.ttc", 0, cjk),         // Microsoft JhengHei
    ("YuGothM.ttc", 0, cjk),      // Yu Gothic Medium
    ("meiryo.ttc", 0, cjk),       // Meiryo
    ("malgun.ttf", 0, cjk),       // Malgun Gothic (Hangul)
    ("simsun.ttc", 0, cjk),       // SimSun
    ("simsunb.ttf", 0, cjk),      // SimSun-ExtB (rare ideographs)
    ("seguiemj.ttf", 0, emoji),   // Segoe UI Emoji, drawn in one colour
    ("seguisym.ttf", 0, not_cjk), // Segoe UI Symbol
    ("segoeui.ttf", 0, other),    // Arabic, Hebrew, Armenian, Georgian, …
    ("Nirmala.ttc", 0, other),    // Indic scripts (Windows 11)
    ("Nirmala.ttf", 0, other),    // Indic scripts (Windows 10)
    ("LeelawUI.ttf", 0, other),   // Thai, Lao, Khmer
];

/// Common font files of Linux and BSD distributions, found anywhere below the usual font
/// folders (each distribution puts them in a different subfolder). The Noto CJK collections
/// hold the Japanese, Korean, Simplified and Traditional Chinese faces in that order; face 2
/// (Simplified Chinese) also has kana and Hangul. Colour emoji fonts such as Noto Color Emoji
/// only have pictures, which this renderer cannot draw, so only outline emoji fonts are listed.
#[cfg(not(windows))]
const WANTED: &[Wanted] = &[
    ("NotoSansCJK-Medium.ttc", 2, cjk),
    ("NotoSansCJK-Regular.ttc", 2, cjk),
    ("NotoSansCJK-VF.ttc", 2, cjk),
    ("NotoSansCJK-VF.otf.ttc", 2, cjk),
    ("NotoSansCJKsc-Medium.otf", 0, cjk),
    ("NotoSansCJKsc-Regular.otf", 0, cjk),
    ("NotoSansSC-Regular.otf", 0, cjk),
    ("wqy-microhei.ttc", 0, cjk),
    ("wqy-zenhei.ttc", 0, cjk),
    ("DroidSansFallbackFull.ttf", 0, cjk),
    ("DroidSansFallback.ttf", 0, cjk),
    ("NotoEmoji-Regular.ttf", 0, emoji),
    ("NotoEmoji[wght].ttf", 0, emoji),
    ("Symbola.ttf", 0, emoji),
    ("DejaVuSans.ttf", 0, not_cjk),
    ("NotoSansArabic-Regular.ttf", 0, other),
    ("NotoSansHebrew-Regular.ttf", 0, other),
    ("NotoSansThai-Regular.ttf", 0, other),
    ("NotoSansDevanagari-Regular.ttf", 0, other),
    ("FreeSans.ttf", 0, other),
];

#[cfg(windows)]
fn system_candidates() -> Vec<Candidate> {
    let windows =
        std::env::var_os("WINDIR").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
    let fonts = windows.join("Fonts");
    WANTED
        .iter()
        .map(|&(name, index, covers)| Candidate {
            path: fonts.join(name),
            index,
            covers,
        })
        .collect()
}

#[cfg(not(windows))]
fn system_candidates() -> Vec<Candidate> {
    let mut roots = vec![
        PathBuf::from("/usr/share/fonts"),
        PathBuf::from("/usr/local/share/fonts"),
    ];
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        roots.push(home.join(".local/share/fonts"));
        roots.push(home.join(".fonts"));
    }
    let mut found = Vec::new();
    for root in &roots {
        find_files(root, 0, &mut found);
    }
    candidates(WANTED, &found)
}

/// The wanted fonts among `found`, in the order of `wanted`; the first file of a name wins.
#[cfg(any(not(windows), test))]
fn candidates(wanted: &[Wanted], found: &[PathBuf]) -> Vec<Candidate> {
    wanted
        .iter()
        .filter_map(|&(name, index, covers)| {
            let path = found.iter().find(|path| {
                path.file_name()
                    .is_some_and(|file| file.eq_ignore_ascii_case(name))
            })?;
            Some(Candidate {
                path: path.clone(),
                index,
                covers,
            })
        })
        .collect()
}

/// Font files below `dir`. The depth limit keeps a symlink loop from recursing forever.
#[cfg(not(windows))]
fn find_files(dir: &Path, depth: u8, found: &mut Vec<PathBuf>) {
    const MAX_DEPTH: u8 = 5;
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for path in entries.flatten().map(|entry| entry.path()) {
        if path.is_dir() {
            if depth < MAX_DEPTH {
                find_files(&path, depth + 1, found);
            }
        } else if is_font(&path) {
            found.push(path);
        }
    }
}

#[cfg(not(windows))]
fn is_font(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        ["ttf", "otf", "ttc"]
            .iter()
            .any(|f| e.eq_ignore_ascii_case(f))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    /// The bundled Latin font and a few CJK glyphs (from Noto Sans CJK SC, SIL OFL 1.1) as
    /// faces 0 and 1 of one collection.
    fn fixture() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/latin-and-cjk-subset.ttc")
    }

    #[test]
    fn finds_the_glyph_in_the_right_face_of_a_collection() {
        let fallbacks = Fallbacks::new(|| {
            vec![Candidate {
                path: fixture(),
                index: 1,
                covers: cjk,
            }]
        });
        for c in ['中', '文', '明', '日', '本', '語', '한', '국'] {
            let (i, font) = fallbacks.find(c).expect("found");
            assert_eq!(i, 0);
            assert!(font.charmap().map(c).is_some());
        }
        // Face 0 of the same file is the Latin font, without CJK.
        let latin = Fallbacks::new(|| {
            vec![Candidate {
                path: fixture(),
                index: 0,
                covers: cjk,
            }]
        });
        assert!(latin.find('中').is_none());
    }

    #[test]
    fn missing_or_broken_files_and_other_scripts_are_skipped() {
        let fallbacks = Fallbacks::new(|| {
            vec![
                Candidate {
                    path: PathBuf::from("/nonexistent/font.ttc"),
                    index: 0,
                    covers: cjk,
                },
                Candidate {
                    // Not a font.
                    path: Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml"),
                    index: 0,
                    covers: cjk,
                },
                Candidate {
                    path: fixture(),
                    index: 5,
                    covers: cjk,
                },
                Candidate {
                    path: fixture(),
                    index: 1,
                    covers: cjk,
                },
            ]
        });
        assert_eq!(fallbacks.find('中').map(|(i, _)| i), Some(3));
        // Not in any font.
        assert!(fallbacks.find('龍').is_none());
        // Not read at all for text the fonts are not listed for.
        assert!(fallbacks.find('ب').is_none());
        assert!(fallbacks.fonts()[3].data.get().is_some());
        let only_emoji = Fallbacks::new(|| {
            vec![Candidate {
                path: fixture(),
                index: 1,
                covers: emoji,
            }]
        });
        assert!(only_emoji.find('中').is_none());
        assert!(only_emoji.fonts()[0].data.get().is_none());
    }

    #[test]
    fn the_scripts_are_told_apart() {
        for c in ['中', 'あ', 'カ', '한', '。', '！', '𠀀'] {
            assert!(cjk(c) && !emoji(c) && !other(c), "{c}");
        }
        for c in ['😀', '🎮', '☕', '✨'] {
            assert!(emoji(c) && !cjk(c), "{c}");
        }
        for c in ['ب', 'ש', 'ก', 'क', 'A'] {
            assert!(other(c), "{c}");
        }
    }

    #[test]
    fn wanted_fonts_are_picked_in_order_wherever_they_are() {
        let found = [
            PathBuf::from("/usr/share/fonts/TTF/DejaVuSans.ttf"),
            PathBuf::from("/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc"),
            PathBuf::from("/usr/share/fonts/noto-cjk/notosanscjk-medium.ttc"),
        ];
        let wanted: &[Wanted] = &[
            ("NotoSansCJK-Medium.ttc", 2, cjk),
            ("NotoSansCJK-Regular.ttc", 2, cjk),
            ("wqy-microhei.ttc", 0, cjk),
            ("DejaVuSans.ttf", 0, other),
        ];
        let list = candidates(wanted, &found);
        let paths: Vec<_> = list.iter().map(|c| c.path.clone()).collect();
        assert_eq!(
            paths,
            [found[2].clone(), found[1].clone(), found[0].clone()]
        );
        assert_eq!(list[0].index, 2);
    }

    #[test]
    fn this_systems_list_only_names_font_files() {
        // Whatever is installed here; the list may be empty on a bare CI runner.
        for candidate in system_candidates() {
            let name = candidate
                .path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("");
            assert!(
                WANTED.iter().any(|w| w.0.eq_ignore_ascii_case(name)),
                "{name}"
            );
        }
    }
}

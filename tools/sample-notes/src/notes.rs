//! What is in the made-up notes. Most are ordinary; the first few are the
//! cases that break note apps (see [`special`]).

use std::fmt::Write as _;

/// Lines of the long note.
pub const LONG_LINES: usize = 10_000;
/// Notes that link to the popular one, when there are that many.
pub const POPULAR_LINKS: usize = 500;
/// Name of the note many others link to.
pub const POPULAR: &str = "Índice general";
/// In one note of each thousand: something rare to look for.
pub const RARE: &str = "aguja escondida";

/// Folders the ordinary notes go to. The first one takes half of them:
/// more than an explorer may expect in a single folder.
const FOLDERS: [&str; 6] = [
    "Diario",
    "Proyectos/Casa",
    "Proyectos/Año nuevo",
    "Lecturas",
    "Recetas/Postres/Navideños",
    "Ideas sueltas",
];

const WORDS: [&str; 40] = [
    "proyecto", "reunión", "idea", "café", "lunes", "factura", "código", "árbol", "viaje", "libro",
    "receta", "compra", "ventana", "índice", "enlace", "título", "semana", "cliente", "diseño",
    "prueba", "terminal", "nota", "mañana", "tarea", "lista", "rápido", "memoria", "archivo",
    "carpeta", "número", "de", "la", "que", "el", "en", "y", "un", "para", "con", "año",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    pub notes: usize,
    /// Of an ordinary note, on average.
    pub words: usize,
    pub seed: u64,
}

impl Default for Options {
    fn default() -> Self {
        Self { notes: 5000, words: 300, seed: 1 }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    /// From the folder of the notes, with `/`.
    pub path: String,
    pub text: String,
}

/// Xorshift: enough for text, and the same on every system.
#[derive(Debug)]
struct Random(u64);

impl Random {
    /// A number under `end`.
    fn below(&mut self, end: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % end.max(1) as u64) as usize
    }

    fn word(&mut self) -> &'static str {
        WORDS[self.below(WORDS.len())]
    }
}

/// Exactly `options.notes` notes, no two with the same path.
pub fn generate(options: Options) -> Vec<Note> {
    // Zero would stay zero forever.
    let mut random = Random(options.seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let mut notes = special();
    notes.truncate(options.notes);
    let ordinary = options.notes - notes.len();
    for i in 0..ordinary {
        notes.push(note(i, ordinary, options.words, &mut random));
    }
    notes
}

fn name(i: usize) -> String {
    // Not only ASCII: names are compared, sorted and written to disk.
    format!("{} {i:04}", ["Reunión", "Año", "Idea", "Résumé", "Diseño"][i % 5])
}

fn note(i: usize, total: usize, words: usize, random: &mut Random) -> Note {
    let folder = if i.is_multiple_of(2) { FOLDERS[0] } else { FOLDERS[1 + i / 2 % 5] };
    let mut text = String::new();
    if i.is_multiple_of(10) {
        text.push_str("---\ntags: [prueba, inventada]\n---\n\n");
    }
    let _ = write!(text, "# {}\n\n", name(i));
    if i < POPULAR_LINKS {
        let _ = write!(text, "Volver a [[{POPULAR}]].\n\n");
    }
    // From half to one and a half times the average.
    let count = words / 2 + random.below(words + 1);
    for w in 1..=count {
        text.push_str(random.word());
        match w % 60 {
            0 => text.push_str(".\n\n"),
            30 => {
                let target = name(random.below(total));
                let _ = match random.below(3) {
                    0 => write!(text, " [[{target}]] "),
                    1 => write!(text, " [[{target}|otro nombre]] "),
                    _ => write!(text, " [[{target}#Tareas]] "),
                };
            }
            _ => text.push(' '),
        }
    }
    let done = if i.is_multiple_of(3) { 'x' } else { ' ' };
    let _ =
        write!(text, "\n\n## Tareas\n\n- [{done}] {}\n- [ ] {}\n", random.word(), random.word());
    if i % 1000 == 7 {
        let _ = write!(text, "\n{RARE}\n");
    }
    Note { path: format!("{folder}/{}.md", name(i)), text }
}

/// The hard cases.
fn special() -> Vec<Note> {
    let mut long = String::from("# Nota larga\n\n");
    for line in 3..=LONG_LINES {
        // Some lines wrap several times, some are empty.
        let text = match line % 7 {
            0 => String::new(),
            1 => {
                "Una línea larga, con tildes y eñes, que ocupa varias filas en pantalla. ".repeat(6)
            }
            _ => format!("Línea {line}: mañana habrá café ☕ y pan."),
        };
        long.push_str(&text);
        long.push('\n');
    }
    let note = |path: &str, text: &str| Note { path: path.to_owned(), text: text.to_owned() };
    vec![
        note(&format!("{POPULAR}.md"), "# Índice general\n\nMuchas notas enlazan aquí.\n"),
        note("Nota larga.md", &long),
        note(
            "Caracteres.md",
            "# Ñandú, pingüino y corazón\n\nEmojis: 😀 ❤️ 👍🏽 👨‍👩‍👧 🇨🇱\n\n\
             Tilde aparte: cafe\u{301}. Otras escrituras: 日本語, 한국어, Ελληνικά.\n",
        ),
        // Links that are not links: renaming a note must leave them alone.
        note(
            "Enlaces en código.md",
            "# Enlaces en código\n\nUno de verdad: [[Índice general]].\n\n\
             En línea: `[[Índice general]]`.\n\n```md\n[[Índice general]]\n```\n\n\
             Escapado: \\[\\[Índice general\\]\\]. Sin cerrar: [[Índice general.\n",
        ),
        // The same name in two folders.
        note("Proyectos/Casa/Pendientes.md", "# Pendientes de la casa\n"),
        note("Lecturas/Pendientes.md", "# Lecturas pendientes\n"),
        note(
            "Enlaces repetidos.md",
            "# Enlaces repetidos\n\n[[Pendientes]], [[Lecturas/Pendientes]] y [[No existe]].\n",
        ),
        note("Fin de línea de Windows.md", "\u{feff}# Con marca y CRLF\r\n\r\nDos líneas.\r\n"),
        note("Vacía.md", ""),
        note("Sin salto final.md", "# Sin salto final\n\nTermina aquí"),
    ]
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    fn some(notes: usize) -> Vec<Note> {
        generate(Options { notes, words: 40, seed: 1 })
    }

    #[test]
    fn gives_as_many_notes_as_asked_each_with_its_path() {
        for count in [0, 3, 10, 3000] {
            let notes = some(count);
            assert_eq!(notes.len(), count);
            // Windows does not tell capital letters apart.
            let paths: HashSet<String> = notes.iter().map(|n| n.path.to_lowercase()).collect();
            assert_eq!(paths.len(), count);
        }
    }

    #[test]
    fn the_same_options_give_the_same_notes() {
        assert_eq!(some(200), some(200));
        assert_ne!(some(200), generate(Options { notes: 200, words: 40, seed: 2 }));
    }

    #[test]
    fn paths_are_valid_on_windows() {
        for note in some(100) {
            assert!(
                !note.path.contains(['\\', ':', '*', '?', '"', '<', '>', '|']),
                "{}",
                note.path
            );
        }
    }

    #[test]
    fn the_long_note_is_as_long_as_it_says() {
        let notes = some(10);
        let long = notes.iter().find(|n| n.path == "Nota larga.md").expect("there");
        assert_eq!(long.text.lines().count(), LONG_LINES);
    }

    #[test]
    fn the_popular_note_has_its_links() {
        let link = format!("Volver a [[{POPULAR}]]");
        let count = some(1000).iter().filter(|n| n.text.contains(&link)).count();
        assert_eq!(count, POPULAR_LINKS);
    }

    #[test]
    fn a_folder_has_more_notes_than_the_explorer_of_the_terminal_shows() {
        let notes = some(5000);
        assert!(notes.iter().filter(|n| n.path.starts_with("Diario/")).count() > 2000);
    }
}

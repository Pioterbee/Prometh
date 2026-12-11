//! Komunikaty systemowe w rozmowach („Ania dodaje: Bartek”), niezależne od języka.
//!
//! W bazie zapisujemy kod komunikatu i jego argumenty, a tekst powstaje dopiero
//! przy wyświetlaniu — w języku telefonu ([`render`]). Starsze komunikaty
//! (sprzed wersji 1.1, zapisane gotowym tekstem po polsku) wyświetlają się bez zmian.

use crate::disappearing::DISAPPEARING_LABELS;

/// Początek zakodowanego komunikatu (znak, którego nie da się wpisać w nazwie).
const MARK: char = '\u{1}';
/// Separator argumentów.
const SEP: char = '\u{1f}';

/// Język wyświetlania komunikatów systemowych.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Lang {
    /// Polski.
    #[default]
    Pl,
    /// Angielski (także dla każdego innego języka telefonu).
    En,
}

impl Lang {
    /// Język z kodu BCP 47 (`pl`, `pl-PL`, `en-GB`…); nieznany → angielski.
    pub fn from_tag(tag: &str) -> Lang {
        let primary = tag.split(['-', '_']).next().unwrap_or("");
        if primary.eq_ignore_ascii_case("pl") {
            Lang::Pl
        } else {
            Lang::En
        }
    }
}

/// Komunikat systemowy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notice {
    /// Tworzysz grupę.
    GroupCreated,
    /// Opuszczasz grupę.
    YouLeft,
    /// Ktoś opuszcza grupę.
    MemberLeft { name: String },
    /// Administrator usuwa cię z grupy.
    RemovedYou { by: String },
    /// Ktoś dodaje cię do grupy.
    AddedYou { by: String },
    /// Zmiana nazwy grupy (`by: None` — przez ciebie).
    Renamed { by: Option<String>, name: String },
    /// Dodanie osób (`by: None` — przez ciebie).
    Added { by: Option<String>, names: String },
    /// Usunięcie osób (`by: None` — przez ciebie).
    Removed { by: Option<String>, names: String },
    /// Nadanie lub odebranie uprawnień administratora.
    Admin { name: String, granted: bool },
    /// Ustawienie znikających wiadomości (0 — wyłączone).
    Disappearing { by_me: bool, seconds: u32 },
}

impl Notice {
    /// Postać zapisywana w bazie.
    pub fn encode(&self) -> String {
        let (code, args): (&str, Vec<&str>) = match self {
            Notice::GroupCreated => ("group.created", vec![]),
            Notice::YouLeft => ("group.you_left", vec![]),
            Notice::MemberLeft { name } => ("group.left", vec![name]),
            Notice::RemovedYou { by } => ("group.removed_you", vec![by]),
            Notice::AddedYou { by } => ("group.added_you", vec![by]),
            Notice::Renamed { by: None, name } => ("group.you_renamed", vec![name]),
            Notice::Renamed { by: Some(by), name } => ("group.renamed", vec![by, name]),
            Notice::Added { by: None, names } => ("group.you_added", vec![names]),
            Notice::Added {
                by: Some(by),
                names,
            } => ("group.added", vec![by, names]),
            Notice::Removed { by: None, names } => ("group.you_removed", vec![names]),
            Notice::Removed {
                by: Some(by),
                names,
            } => ("group.removed", vec![by, names]),
            Notice::Admin {
                name,
                granted: true,
            } => ("group.admin_on", vec![name]),
            Notice::Admin {
                name,
                granted: false,
            } => ("group.admin_off", vec![name]),
            Notice::Disappearing { by_me, seconds } => {
                let code = if *by_me { "timer.you" } else { "timer.contact" };
                return format!("{MARK}{code}{SEP}{seconds}");
            }
        };
        let mut s = String::from(MARK);
        s.push_str(code);
        for a in args {
            s.push(SEP);
            // Separator w nazwie zepsułby odczyt — nazwy go nie zawierają
            // (walidacja), ale na wszelki wypadek go usuwamy.
            s.extend(a.chars().filter(|&c| c != SEP && c != MARK));
        }
        s
    }

    /// Odczyt z bazy; `None` dla starszych komunikatów zapisanych tekstem.
    pub fn decode(text: &str) -> Option<Notice> {
        let rest = text.strip_prefix(MARK)?;
        let mut parts = rest.split(SEP);
        let code = parts.next()?;
        let args: Vec<String> = parts.map(str::to_owned).collect();
        let arg = |i: usize| args.get(i).cloned();
        Some(match code {
            "group.created" => Notice::GroupCreated,
            "group.you_left" => Notice::YouLeft,
            "group.left" => Notice::MemberLeft { name: arg(0)? },
            "group.removed_you" => Notice::RemovedYou { by: arg(0)? },
            "group.added_you" => Notice::AddedYou { by: arg(0)? },
            "group.you_renamed" => Notice::Renamed {
                by: None,
                name: arg(0)?,
            },
            "group.renamed" => Notice::Renamed {
                by: Some(arg(0)?),
                name: arg(1)?,
            },
            "group.you_added" => Notice::Added {
                by: None,
                names: arg(0)?,
            },
            "group.added" => Notice::Added {
                by: Some(arg(0)?),
                names: arg(1)?,
            },
            "group.you_removed" => Notice::Removed {
                by: None,
                names: arg(0)?,
            },
            "group.removed" => Notice::Removed {
                by: Some(arg(0)?),
                names: arg(1)?,
            },
            "group.admin_on" => Notice::Admin {
                name: arg(0)?,
                granted: true,
            },
            "group.admin_off" => Notice::Admin {
                name: arg(0)?,
                granted: false,
            },
            "timer.you" | "timer.contact" => Notice::Disappearing {
                by_me: code == "timer.you",
                seconds: arg(0)?.parse().ok()?,
            },
            _ => return None,
        })
    }

    /// Tekst do wyświetlenia.
    pub fn text(&self, lang: Lang) -> String {
        match lang {
            Lang::Pl => self.pl(),
            Lang::En => self.en(),
        }
    }

    fn pl(&self) -> String {
        match self {
            Notice::GroupCreated => "Tworzysz grupę".into(),
            Notice::YouLeft => "Opuszczasz grupę".into(),
            Notice::MemberLeft { name } => format!("{name} opuszcza grupę"),
            Notice::RemovedYou { by } => format!("{by} usuwa cię z grupy"),
            Notice::AddedYou { by } => format!("{by} dodaje cię do grupy"),
            Notice::Renamed { by: None, name } => format!("Zmieniasz nazwę grupy na „{name}”"),
            Notice::Renamed { by: Some(by), name } => {
                format!("{by} zmienia nazwę grupy na „{name}”")
            }
            Notice::Added { by: None, names } => format!("Dodajesz: {names}"),
            Notice::Added {
                by: Some(by),
                names,
            } => format!("{by} dodaje: {names}"),
            Notice::Removed { by: None, names } => format!("Usuwasz: {names}"),
            Notice::Removed {
                by: Some(by),
                names,
            } => format!("{by} usuwa: {names}"),
            Notice::Admin {
                name,
                granted: true,
            } => format!("{name} jest teraz administratorem"),
            Notice::Admin {
                name,
                granted: false,
            } => format!("{name} nie jest już administratorem"),
            Notice::Disappearing { by_me, seconds } => {
                let who = if *by_me {
                    "Ustawiono"
                } else {
                    "Kontakt ustawił"
                };
                if *seconds == 0 {
                    format!("{who}: wiadomości nie znikają")
                } else {
                    format!(
                        "{who} znikające wiadomości: {}",
                        duration(*seconds, Lang::Pl)
                    )
                }
            }
        }
    }

    fn en(&self) -> String {
        match self {
            Notice::GroupCreated => "You created the group".into(),
            Notice::YouLeft => "You left the group".into(),
            Notice::MemberLeft { name } => format!("{name} left the group"),
            Notice::RemovedYou { by } => format!("{by} removed you from the group"),
            Notice::AddedYou { by } => format!("{by} added you to the group"),
            Notice::Renamed { by: None, name } => format!("You renamed the group to “{name}”"),
            Notice::Renamed { by: Some(by), name } => {
                format!("{by} renamed the group to “{name}”")
            }
            Notice::Added { by: None, names } => format!("You added: {names}"),
            Notice::Added {
                by: Some(by),
                names,
            } => format!("{by} added: {names}"),
            Notice::Removed { by: None, names } => format!("You removed: {names}"),
            Notice::Removed {
                by: Some(by),
                names,
            } => format!("{by} removed: {names}"),
            Notice::Admin {
                name,
                granted: true,
            } => format!("{name} is now an admin"),
            Notice::Admin {
                name,
                granted: false,
            } => format!("{name} is no longer an admin"),
            Notice::Disappearing { by_me, seconds } => {
                let who = if *by_me { "You" } else { "Your contact" };
                if *seconds == 0 {
                    format!("{who} turned off disappearing messages")
                } else {
                    format!(
                        "{who} set disappearing messages to {}",
                        duration(*seconds, Lang::En)
                    )
                }
            }
        }
    }
}

/// Opis czasu znikania w danym języku.
pub fn duration(seconds: u32, lang: Lang) -> &'static str {
    DISAPPEARING_LABELS
        .iter()
        .find(|(s, _, _)| *s == seconds)
        .map(|(_, pl, en)| if lang == Lang::Pl { *pl } else { *en })
        .unwrap_or(if lang == Lang::Pl {
            "inny czas"
        } else {
            "custom time"
        })
}

/// Tekst komunikatu systemowego do wyświetlenia; zwykły tekst bez zmian.
pub fn render(text: &str, lang: Lang) -> String {
    match Notice::decode(text) {
        Some(n) => n.text(lang),
        None => text.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all() -> Vec<Notice> {
        let s = |x: &str| x.to_string();
        vec![
            Notice::GroupCreated,
            Notice::YouLeft,
            Notice::MemberLeft { name: s("Ania") },
            Notice::RemovedYou { by: s("Ania") },
            Notice::AddedYou { by: s("Ania") },
            Notice::Renamed {
                by: None,
                name: s("Rodzina"),
            },
            Notice::Renamed {
                by: Some(s("Ania")),
                name: s("Rodzina"),
            },
            Notice::Added {
                by: None,
                names: s("Bartek, Cezary"),
            },
            Notice::Added {
                by: Some(s("Ania")),
                names: s("Bartek"),
            },
            Notice::Removed {
                by: None,
                names: s("Bartek"),
            },
            Notice::Removed {
                by: Some(s("Ania")),
                names: s("Bartek"),
            },
            Notice::Admin {
                name: s("Bartek"),
                granted: true,
            },
            Notice::Admin {
                name: s("Bartek"),
                granted: false,
            },
            Notice::Disappearing {
                by_me: true,
                seconds: 0,
            },
            Notice::Disappearing {
                by_me: false,
                seconds: 3600,
            },
        ]
    }

    #[test]
    fn round_trip_and_both_languages() {
        for n in all() {
            let enc = n.encode();
            assert_eq!(Notice::decode(&enc), Some(n.clone()), "{enc:?}");
            let pl = render(&enc, Lang::Pl);
            let en = render(&enc, Lang::En);
            assert!(!pl.contains(MARK) && !en.contains(MARK));
            assert_ne!(pl, en, "{n:?}");
        }
        assert_eq!(
            render(
                &Notice::MemberLeft {
                    name: "Ania".into()
                }
                .encode(),
                Lang::En
            ),
            "Ania left the group"
        );
        assert_eq!(
            render(
                &Notice::Disappearing {
                    by_me: false,
                    seconds: 3600
                }
                .encode(),
                Lang::Pl
            ),
            "Kontakt ustawił znikające wiadomości: 1 godzina"
        );
    }

    #[test]
    fn legacy_text_and_garbage_pass_through() {
        assert_eq!(
            render("Ania opuszcza grupę", Lang::En),
            "Ania opuszcza grupę"
        );
        assert_eq!(
            render("\u{1}nieznany\u{1f}x", Lang::En),
            "\u{1}nieznany\u{1f}x"
        );
        assert_eq!(Notice::decode("\u{1}group.left"), None);
        assert_eq!(
            Notice::decode("\u{1}timer.you\u{1f}abc"),
            None,
            "zły czas nie może wywołać paniki"
        );
    }

    #[test]
    fn separator_in_name_is_dropped() {
        let n = Notice::MemberLeft {
            name: "A\u{1f}n\u{1}ia".into(),
        };
        assert_eq!(
            Notice::decode(&n.encode()),
            Some(Notice::MemberLeft {
                name: "Ania".into()
            })
        );
    }

    #[test]
    fn language_tags() {
        assert_eq!(Lang::from_tag("pl"), Lang::Pl);
        assert_eq!(Lang::from_tag("pl-PL"), Lang::Pl);
        assert_eq!(Lang::from_tag("en_GB"), Lang::En);
        assert_eq!(Lang::from_tag("de"), Lang::En);
        assert_eq!(Lang::from_tag(""), Lang::En);
    }
}

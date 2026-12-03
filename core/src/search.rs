//! Wyszukiwanie w historii (US-6.2) i usuwanie pojedynczych wiadomości.
//!
//! Indeks pełnotekstowy (SQLite FTS5) leży w tej samej zaszyfrowanej bazie co
//! wiadomości. Tekst jest w nim „ujednolicony”: małe litery i bez polskich
//! znaków, więc „zolw” znajdzie „Żółw”, a „Łódź” — „lodz”.

use rusqlite::params;

use crate::error::{Error, Result};
use crate::messenger::Prometh;
use crate::protocol::MessageId;
use crate::types::SearchHit;

/// Ujednolicenie znaku: mała litera, polskie znaki → litery łacińskie.
/// Zawsze jeden znak na jeden znak, żeby pozycje w tekście się zgadzały.
fn fold_char(c: char) -> char {
    let lower = c.to_lowercase().next().unwrap_or(c);
    match lower {
        'ą' => 'a',
        'ć' => 'c',
        'ę' => 'e',
        'ł' => 'l',
        'ń' => 'n',
        'ó' => 'o',
        'ś' => 's',
        'ź' | 'ż' => 'z',
        other => other,
    }
}

/// Tekst do indeksu i zapytań.
pub fn fold(text: &str) -> String {
    text.chars().map(fold_char).collect()
}

/// Słowa zapytania (litery i cyfry), już ujednolicone.
fn query_words(query: &str) -> Vec<String> {
    fold(query)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .take(8)
        .collect()
}

/// Fragment oryginalnego tekstu wokół pierwszego znalezionego słowa.
fn snippet(body: &str, words: &[String]) -> String {
    const CONTEXT: usize = 30;
    let original: Vec<char> = body.chars().collect();
    let folded: Vec<char> = original.iter().map(|&c| fold_char(c)).collect();
    let hit = words.iter().find_map(|w| {
        let w: Vec<char> = w.chars().collect();
        folded.windows(w.len()).position(|win| win == w.as_slice())
    });
    let Some(pos) = hit else {
        return original.iter().take(2 * CONTEXT).collect();
    };
    let start = pos.saturating_sub(CONTEXT);
    let end = (pos + CONTEXT * 2).min(original.len());
    let mut s: String = original[start..end].iter().collect();
    if start > 0 {
        s.insert(0, '…');
    }
    if end < original.len() {
        s.push('…');
    }
    s.replace('\n', " ")
}

impl Prometh {
    /// Szuka wiadomości zawierających wszystkie słowa zapytania (także początki
    /// słów: „wak” znajdzie „wakacje”). Najnowsze najpierw.
    pub fn search(&self, query: &str, limit: u32) -> Result<Vec<SearchHit>> {
        let words = query_words(query);
        if words.is_empty() {
            return Ok(Vec::new());
        }
        // Każde słowo jako fraza z gwiazdką — bez interpretowania składni FTS z tekstu użytkownika.
        let fts_query = words
            .iter()
            .map(|w| format!("\"{}\"*", w.replace('"', "")))
            .collect::<Vec<_>>()
            .join(" ");
        let mut stmt = self.connection().prepare(
            "SELECT m.id, coalesce(m.contact_id, 0), m.outgoing, m.sent_at, m.body, f.name, m.group_id
             FROM messages_fts s
             JOIN messages m ON m.id = s.mid
             LEFT JOIN files f ON f.message_id = m.id
             WHERE messages_fts MATCH ?1
             ORDER BY m.sent_at DESC
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![fts_query, limit.min(200)], |r| {
            let id: Vec<u8> = r.get(0)?;
            let body: String = r.get(4)?;
            let name: Option<String> = r.get(5)?;
            let group: Option<Vec<u8>> = r.get(6)?;
            Ok((id, r.get(1)?, r.get(2)?, r.get(3)?, body, name, group))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (id, contact_id, outgoing, sent_at, body, name, group) = row?;
            let Ok(message_id) = <MessageId>::try_from(id.as_slice()) else {
                continue;
            };
            let text = match name {
                Some(n) if body.is_empty() => format!("📎 {n}"),
                Some(n) => format!("📎 {n}: {body}"),
                None => body,
            };
            out.push(SearchHit {
                contact_id,
                message_id,
                outgoing,
                sent_at,
                group_id: group.and_then(|g| g.as_slice().try_into().ok()),
                snippet: snippet(&text, &words),
            });
        }
        Ok(out)
    }

    /// Usuwa wiadomość tylko na tym telefonie (razem z plikiem i reakcjami).
    /// Wiadomość jeszcze niewysłana przestaje czekać w kolejce.
    pub fn delete_message(&mut self, message_id: &MessageId) -> Result<()> {
        let tx = self.connection_mut().transaction()?;
        tx.execute(
            "DELETE FROM outbox WHERE message_id = ?1",
            params![&message_id[..]],
        )?;
        let n = tx.execute(
            "DELETE FROM messages WHERE id = ?1",
            params![&message_id[..]],
        )?;
        if n == 0 {
            return Err(Error::MessageNotFound);
        }
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folding_polish_letters() {
        assert_eq!(fold("Żółw ŁÓDŹ Gęś"), "zolw lodz ges");
        assert_eq!(fold("Zażółć gęślą jaźń").chars().count(), 17);
    }

    #[test]
    fn snippet_keeps_original_letters() {
        let body = "Wczoraj byliśmy na długim spacerze nad jeziorem, a potem w Łodzi na lodach.";
        let s = snippet(body, &["lodzi".to_string()]);
        assert!(s.contains("Łodzi"), "{s}");
        assert!(s.starts_with('…'));
    }
}

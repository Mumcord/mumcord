//! Local full-text search over the chat history (spec 16 FR-16.32, section 7).

#[cfg(test)]
mod tests {
    use rusqlite::Connection;

    /// The bundled SQLite must offer FTS5 with the trigram tokenizer (spec 16 section 8):
    /// substring matches in any language, independent of case.
    #[test]
    fn the_bundled_sqlite_has_fts5_with_the_trigram_tokenizer() {
        let conn = Connection::open_in_memory().expect("open");
        conn.execute_batch(
            "CREATE VIRTUAL TABLE t USING fts5(text, tokenize = 'trigram');
             INSERT INTO t (rowid, text) VALUES (1, 'Hello Wonderful World');
             INSERT INTO t (rowid, text) VALUES (2, '今日は良い天気です');",
        )
        .expect("fts5 trigram");
        let hits = |query: &str| -> Vec<i64> {
            conn.prepare("SELECT rowid FROM t WHERE t MATCH ?1 ORDER BY rowid")
                .expect("prepare")
                .query_map([query], |row| row.get(0))
                .expect("query")
                .collect::<rusqlite::Result<_>>()
                .expect("rows")
        };
        assert_eq!(hits("\"nderf\""), vec![1], "substring inside a word");
        assert_eq!(hits("\"WONDER\""), vec![1], "case-insensitive");
        assert_eq!(hits("\"良い天\""), vec![2], "text without spaces");
        assert!(hits("\"absent\"").is_empty());
    }
}

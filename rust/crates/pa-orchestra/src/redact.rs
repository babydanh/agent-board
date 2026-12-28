//! Hides what looks like a secret in text that leaves its origin: search results (F7), past
//! conversations (F6) and the read-only link (F11). A guess by shape, not a promise.

use std::borrow::Cow;
use std::sync::LazyLock;

use regex::Regex;

/// What takes the place of a hidden value.
pub const HIDDEN: &str = "[đã che]";

/// Each pattern with what stays of a match; applied in this order.
static RULES: LazyLock<Vec<(Option<Regex>, &str)>> = LazyLock::new(|| {
    [
        // A private key, also one that was cut off.
        (
            r"(?s)-----BEGIN [A-Z ]*PRIVATE KEY(?: BLOCK)?-----.*?(?:-----END [A-Z ]*PRIVATE KEY(?: BLOCK)?-----|\z)",
            HIDDEN,
        ),
        // The password of a URL, with or without a user name.
        (r"(://[^/\s:@]*:)[^/\s@]+@", "${1}[đã che]@"),
        // A login without a password that is long enough to be a token.
        (r"(://)[^/\s:@?#]{16,}@", "${1}[đã che]@"),
        // A value after a name that says it is secret; quotes may be escaped, as in `-d "{…}"`.
        (
            r#"(?i)((?:[a-z0-9_]*(?:api[_-]?key|access[_-]?key|secret[_-]?key|private[_-]?key|secret|token|passw(?:or)?d)(?:_[a-z0-9_]+)?|(?-i:[A-Z0-9_]+_(?:KEY|PASS|PWD))|authorization)\\?["']?\s*[:=]\s*)(?:\\"[^"\\]*\\"|"[^"]*"|'[^']*'|(?:bearer|basic|token|apikey)\s+[^\s"',;]+|[^\s"',;&]+)"#,
            "${1}[đã che]",
        ),
        // The same given to a program.
        (
            r#"(?i)(--(?:password|passwd|token|secret|api-key)[= ]+)(?:"[^"]*"|'[^']*'|[^\s"']+)"#,
            "${1}[đã che]",
        ),
        (
            r"(?i)\b((?:aws_)?(?:secret_access_key|session_token)\s+)[^\s;&|]+",
            "${1}[đã che]",
        ),
        (
            r#"(\b(?:mysql|mysqldump|mariadb|sshpass|docker login)\s(?:[^\n;&|]*?\s)?-p\s*)(?:"[^"]*"|'[^']*'|[^\s"';&|]+)"#,
            "${1}[đã che]",
        ),
        (r#"(\s(?:-u|--user)\s+["']?[^\s:"']+:)[^\s"']+"#, "${1}[đã che]"),
        (
            r"(?i)\b(bearer\s+)[a-z0-9._~+/=-]{8,}",
            "${1}[đã che]",
        ),
        // Shapes of well-known keys and tokens.
        (
            r"\b(?:sk-[A-Za-z0-9_-]{16,}|(?:sk|rk)_(?:live|test)_[A-Za-z0-9]{16,}|whsec_[A-Za-z0-9]{16,}|glpat-[A-Za-z0-9_-]{16,}|npm_[A-Za-z0-9]{30,}|hf_[A-Za-z0-9]{30,}|xapp-[A-Za-z0-9-]{16,}|gsk_[A-Za-z0-9]{20,}|gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,}|xox[baprs]-[A-Za-z0-9-]{10,}|(?:AKIA|ASIA)[0-9A-Z]{16}|AIza[A-Za-z0-9_-]{30,}|eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,})",
            HIDDEN,
        ),
    ]
    .map(|(pattern, keep)| (Regex::new(pattern).ok(), keep))
    .into()
});

/// `text` with secret-looking parts replaced.
#[must_use]
pub fn redact(text: &str) -> String {
    let mut shown = Cow::Borrowed(text);
    for (rule, keep) in RULES.iter() {
        // A rule that does not compile hides everything rather than nothing.
        let Some(rule) = rule else {
            return HIDDEN.to_owned();
        };
        if let Cow::Owned(next) = rule.replace_all(&shown, *keep) {
            shown = Cow::Owned(next);
        }
    }
    shown.into_owned()
}

#[cfg(test)]
mod tests {
    use super::redact;

    #[test]
    fn secret_looking_text_is_hidden() {
        // Built here so that no scanner takes these made-up values for real ones.
        let cases = [
            format!("key sk-{}", "a1".repeat(12)),
            format!("sk-ant-api03-{}", "Zz_9".repeat(8)),
            format!("ghp_{}", "b2".repeat(15)),
            format!("github_pat_{}", "c3".repeat(15)),
            format!("AKIA{}", "ABCD".repeat(4)),
            format!("AIza{}", "d4".repeat(18)),
            format!("gsk_{}", "e5".repeat(16)),
            format!("xoxb-{}", "1f".repeat(10)),
            format!("eyJ{0}.eyJ{0}.{0}", "g6".repeat(8)),
        ];
        for case in cases {
            let secret = case.split(' ').next_back().unwrap();
            let shown = redact(&format!("a {case} b"));
            assert!(!shown.contains(secret), "{case} shown as {shown}");
            assert!(shown.starts_with("a ") && shown.ends_with(" b"), "{shown}");
        }
    }

    #[test]
    fn a_named_value_is_hidden_and_its_name_stays() {
        for (text, secret) in [
            ("Authorization: Bearer abc.def-ghi", "abc.def-ghi"),
            ("password=hunter2 ok", "hunter2"),
            ("\"api_key\": \"xyz123\"", "xyz123"),
            ("export GROQ_API_KEY=abc123", "abc123"),
            ("AWS_SECRET_ACCESS_KEY: q/w+e", "q/w+e"),
            ("PGPASSWORD='p w' psql", "p w"),
            ("https://me:topsecret@host/x", "topsecret"),
            ("http://127.0.0.1:3198/?token=abcd-1234", "abcd-1234"),
        ] {
            let shown = redact(text);
            assert!(!shown.contains(secret), "{text} shown as {shown}");
        }
    }

    #[test]
    fn the_other_ways_a_secret_is_written_are_hidden_too() {
        let token = |prefix: &str| format!("{prefix}{}", "a1B2".repeat(8));
        let prefixed = [
            "sk_live_", "rk_live_", "whsec_", "glpat-", "npm_", "hf_", "xapp-",
        ];
        let mut cases: Vec<(String, String)> = prefixed
            .iter()
            .map(|p| (format!("x {} y", token(p)), token(p)))
            .collect();
        let aws = format!("ASIA{}", "ABCD".repeat(4));
        cases.push((aws.clone(), aws));
        for (text, secret) in [
            ("REDIS_URL=redis://:p4ssw0rd@host:6379", "p4ssw0rd"),
            (r#"-d "{\"password\":\"hunter2\"}""#, "hunter2"),
            ("Authorization: Token abc123def", "abc123def"),
            ("STRIPE_KEY=abc123", "abc123"),
            ("DB_PASS=abc123", "abc123"),
            ("PRIVATE_KEY=0xdeadbeef", "deadbeef"),
            ("secretKey: \"abc123\"", "abc123"),
            ("mysql --password hunter2 db", "hunter2"),
            ("curl -u admin:hunter2 https://h", "hunter2"),
            ("aws configure set aws_secret_access_key abc123", "abc123"),
            ("mysql -uroot -phunter2 db", "hunter2"),
            ("docker login -u me -p hunter2", "hunter2"),
            ("sshpass -p 'hunter2' ssh h", "hunter2"),
        ] {
            cases.push((text.to_owned(), secret.to_owned()));
        }
        for (text, secret) in cases {
            let shown = redact(&text);
            assert!(!shown.contains(&secret), "{text} shown as {shown}");
        }
        let pgp = format!("-----BEGIN PGP {} KEY BLOCK-----\nabc\n", "PRIVATE");
        assert_eq!(redact(&pgp), "[đã che]");
        for text in [
            "docker run -u 1000 -p 80:80 img",
            "sort_key=name",
            "bypass: true",
            "mysql -P 3306 -uroot db",
            "mkdir -p mysql/data",
        ] {
            assert_eq!(redact(text), text);
        }
    }

    #[test]
    fn a_private_key_block_is_hidden_even_when_cut_off() {
        let block = format!("-----BEGIN RSA {} KEY-----\nMIIabc\n", "PRIVATE");
        let whole = format!("x {block}-----END RSA PRIVATE KEY----- y");
        assert_eq!(redact(&whole), "x [đã che] y");
        assert_eq!(redact(&format!("x {block}")), "x [đã che]");
    }

    #[test]
    fn a_long_login_of_a_url_without_a_password_is_hidden() {
        let token = "q7".repeat(8);
        let shown = redact(&format!("clone https://{token}@host.test/x.git"));
        assert_eq!(shown, "clone https://[đã che]@host.test/x.git");
    }

    #[test]
    fn ordinary_text_is_left_alone() {
        for text in [
            "ssh://git@host.test/x.git",
            "https://a-long-host-name.test/@someone",
            "https://a-long-host-name.test?mail=me@host.test",
            "Sửa lưu đội hình, thêm test cho token hết hạn",
            "git commit -m 'fix: password reset page'",
            "const key = items[0].id",
            "max_tokens=4096",
        ] {
            assert_eq!(redact(text), text);
        }
    }
}

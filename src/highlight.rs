//! 只扫描当前排版的围栏代码。保留源字符串，用 UTF-16 偏移向 DirectWrite 传递颜色范围。

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Token
{
    Keyword,
    String,
    Number,
    Comment,
}

pub fn scan<E>(
    lang: &str,
    text: &str,
    mut emit: impl FnMut(Token, u32, u32) -> Result<(), E>,
) -> Result<(), E>
{
    let name = lang.split_whitespace().next().unwrap_or("").to_ascii_lowercase();
    let (comment, block_comments, keywords) = match name.as_str()
    {
        "rs" | "rust" => ("//", true, "as async await break const continue crate dyn else enum extern false fn for if impl in let loop match mod move mut pub ref return self Self static struct super trait true type unsafe use where while"),
        "js" | "javascript" | "ts" | "typescript" | "jsx" | "tsx" =>
            ("//", true, "as async await break case catch class const continue default else export extends false finally for from function if import in instanceof interface let new null of return static switch this throw true try type typeof undefined var while yield"),
        "c" | "cpp" | "c++" | "cs" | "csharp" | "java" | "go" =>
            ("//", true, "abstract auto bool boolean break case catch char class const continue default double else enum false final float for func if import int interface long namespace new nil null package private protected public range return static string struct switch this throw true try type using var void while"),
        "py" | "python" => ("#", false, "and as assert async await break class continue def del elif else except False finally for from if import in is lambda None not or pass raise return True try while with yield"),
        "sh" | "bash" | "zsh" | "shell" | "ps1" | "powershell" | "pwsh" =>
            ("#", false, "break case do done echo elif else esac export fi for foreach function if in local param return then while"),
        "json" => ("", false, "true false null"),
        "toml" | "yml" | "yaml" => ("#", false, "true false null"),
        _ => return Ok(()),
    };
    let mut rest = text;
    let mut offset = 0;
    while let Some(ch) = rest.chars().next()
    {
        let (len, token) = if !comment.is_empty() && rest.starts_with(comment)
        {
            (rest.find('\n').unwrap_or(rest.len()), Some(Token::Comment))
        }
        else if block_comments && rest.starts_with("/*")
        {
            (rest[2..].find("*/").map_or(rest.len(), |i| i + 4), Some(Token::Comment))
        }
        else if ch == '\'' && matches!(name.as_str(), "rs" | "rust") && is_lifetime(rest)
        {
            (1, None)
        }
        else if matches!(ch, '"' | '\'' | '`')
        {
            let mut escaped = false;
            let mut end = ch.len_utf8();
            for c in rest[end..].chars()
            {
                if c == '\n' && ch != '`' { break; }
                end += c.len_utf8();
                if !escaped && c == ch { break; }
                escaped = c == '\\' && !escaped;
            }
            (end, Some(Token::String))
        }
        else if ch.is_ascii_digit()
        {
            let n = rest.bytes().take_while(|b| b.is_ascii_digit() || matches!(b, b'_' | b'.')).count();
            (n, Some(Token::Number))
        }
        else if ch.is_alphabetic() || ch == '_'
        {
            let n = rest.find(|c: char| !c.is_alphanumeric() && c != '_').unwrap_or(rest.len());
            let keyword = keywords.split_ascii_whitespace().any(|word| word == &rest[..n]);
            (n, keyword.then_some(Token::Keyword))
        }
        else
        {
            (ch.len_utf8(), None)
        };
        let units = rest[..len].encode_utf16().count() as u32;
        if let Some(kind) = token { emit(kind, offset, units)?; }
        offset += units;
        rest = &rest[len..];
    }
    Ok(())
}

fn is_lifetime(rest: &str) -> bool
{
    let mut chars = rest[1..].chars();
    chars.next().is_some_and(|c| c.is_alphabetic() || c == '_') && chars.next() != Some('\'')
}

#[cfg(test)]
mod tests
{
    use super::*;

    #[test]
    fn tokens_use_utf16_and_skip_comment_markers_in_strings()
    {
        let text = "let 名 = \"😀//\"; /*注*/ return 42;";
        let utf16: Vec<_> = text.encode_utf16().collect();
        let mut tokens = Vec::new();
        scan("Rust ignore", text, |kind, start, len| {
            let value = String::from_utf16(&utf16[start as usize..(start + len) as usize]).unwrap();
            tokens.push((kind, value));
            Ok::<_, ()>(())
        }).unwrap();
        assert_eq!(tokens, vec![
            (Token::Keyword, "let".into()), (Token::String, "\"😀//\"".into()),
            (Token::Comment, "/*注*/".into()), (Token::Keyword, "return".into()),
            (Token::Number, "42".into()),
        ]);
        scan("text", text, |_, _, _| Err(())).unwrap();
    }
}

//! Recognize the pinned MAS consent form for a single native authorization.
use super::{Error, Result};
use html5ever::tokenizer::states::RawKind;
use html5ever::tokenizer::{BufferQueue, TagKind, Token, TokenSink, TokenSinkResult, Tokenizer};
use std::{cell::RefCell, collections::HashMap};
use url::Url;

#[derive(Default)]
struct Form {
    inside: bool,
    approval: bool,
    invalid: bool,
    forms: usize,
    buttons: usize,
    csrf: Vec<String>,
    links: Vec<String>,
}

struct Parser(RefCell<Form>);
impl TokenSink for Parser {
    type Handle = ();
    fn process_token(&self, token: Token, _: u64) -> TokenSinkResult<()> {
        let mut form = self.0.borrow_mut();
        if let Token::TagToken(tag) = token {
            let name = tag.name.as_ref();
            let attr = |key: &str| {
                tag.attrs
                    .iter()
                    .find(|a| a.name.local.as_ref() == key)
                    .map(|a| a.value.as_ref())
            };
            if tag.kind == TagKind::EndTag {
                if name == "form" {
                    form.inside = false;
                    form.approval = false;
                }
            } else {
                if matches!(name, "base" | "template")
                    || ["form", "formaction", "formmethod"]
                        .iter()
                        .any(|k| attr(k).is_some())
                {
                    form.invalid = true;
                }
                if name == "form" {
                    form.invalid |= form.inside;
                    form.inside = true;
                    form.approval = attr("method").is_some_and(|v| v.eq_ignore_ascii_case("post"))
                        && attr("action").is_none()
                        && attr("class")
                            .unwrap_or("")
                            .split_ascii_whitespace()
                            .any(|c| c == "cpd-form-root");
                    form.forms += usize::from(form.approval);
                }
                if form.approval {
                    form.invalid |= tag.had_duplicate_attributes;
                    match name {
                        "input"
                            if attr("type") == Some("hidden") && attr("name") == Some("csrf") =>
                        {
                            form.csrf.push(attr("value").unwrap_or("").to_owned())
                        }
                        "button"
                            if attr("type").unwrap_or("submit") == "submit"
                                && attr("name").unwrap_or("").is_empty()
                                && attr("value").unwrap_or("").is_empty()
                                && attr("disabled").is_none() =>
                        {
                            form.buttons += 1
                        }
                        "input" | "button" | "select" | "textarea" => form.invalid = true,
                        _ => (),
                    }
                }
                if name == "a"
                    && let Some(link) = attr("href")
                {
                    form.links.push(link.to_owned());
                }
                // A tokenizer sink must select these modes itself. Text inside a
                // script or a raw-text element cannot describe an actionable form.
                match name {
                    "script" => return TokenSinkResult::RawData(RawKind::ScriptData),
                    "title" | "textarea" => return TokenSinkResult::RawData(RawKind::Rcdata),
                    "style" | "iframe" | "noembed" | "noframes" | "noscript" | "xmp" => {
                        return TokenSinkResult::RawData(RawKind::Rawtext);
                    }
                    "plaintext" => return TokenSinkResult::Plaintext,
                    _ => (),
                }
            }
        } else if matches!(token, Token::ParseError(_)) && form.approval {
            form.invalid = true;
        }
        TokenSinkResult::Continue
    }
}

fn params(url: &Url) -> Result<HashMap<String, String>> {
    let mut map = HashMap::new();
    for (k, v) in url.query_pairs() {
        if map.insert(k.into_owned(), v.into_owned()).is_some() {
            return Err(Error::UnexpectedPage);
        }
    }
    Ok(map)
}
pub(crate) fn csrf(
    issuer: &Url,
    first: &Url,
    page: &Url,
    html: &str,
    callback: &str,
    state: &str,
) -> Result<String> {
    let q = params(first)?;
    let id = q.get("id").ok_or(Error::UnexpectedPage)?;
    if first.origin() != issuer.origin()
        || first.path() != "/login"
        || first.fragment().is_some()
        || q.len() != 2
        || q.get("kind").map(String::as_str) != Some("continue_authorization_grant")
        || id.len() != 26
        || !matches!(id.as_bytes()[0], b'0'..=b'7')
        || !id
            .bytes()
            .all(|b| b"0123456789ABCDEFGHJKMNPQRSTVWXYZ".contains(&b))
        || issuer.join(&format!("/consent/{id}")).ok().as_ref() != Some(page)
    {
        return Err(Error::UnexpectedPage);
    }
    let input = BufferQueue::default();
    input.push_back(html.into());
    let parser = Tokenizer::new(Parser(RefCell::default()), Default::default());
    let _ = parser.feed(&input);
    parser.end();
    let f = parser.sink.0.into_inner();
    let mut links = f
        .links
        .iter()
        .filter(|l| l.split('#').next() == Some(callback));
    let link = links
        .next()
        .and_then(|v| Url::parse(v).ok())
        .ok_or(Error::UnexpectedPage)?;
    let mut response = link.clone();
    response.set_query(link.fragment());
    let values = params(&response)?;
    if f.invalid
        || f.inside
        || f.forms != 1
        || f.buttons != 1
        || f.csrf.len() != 1
        || f.csrf[0].is_empty()
        || links.next().is_some()
        || link.query().is_some()
        || values.len() != 2
        || values.get("state").map(String::as_str) != Some(state)
        || values.get("error").map(String::as_str) != Some("access_denied")
    {
        return Err(Error::UnexpectedPage);
    }
    Ok(f.csrf.into_iter().next().unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;
    const ISSUER: &str = "https://mas.example";
    const ID: &str = "01J00000000000000000000001";
    const CALLBACK: &str = "https://mas.example/native/callback";
    const FORM: &str = r#"<form method="POST" class="cpd-form-root">
        <input type="hidden" name="csrf" value="one-use">
        <button type="submit" name="" value="">Continue</button></form>
        <a href="https://mas.example/native/callback#state=pending&amp;error=access_denied">Cancel</a>"#;
    fn attempt(first: &str, page: &str, html: &str) -> Result<String> {
        csrf(
            &Url::parse(ISSUER).unwrap(),
            &Url::parse(first).unwrap(),
            &Url::parse(page).unwrap(),
            html,
            CALLBACK,
            "pending",
        )
    }
    #[test]
    fn only_the_initial_grant_can_be_approved() {
        let first = format!("{ISSUER}/login?kind=continue_authorization_grant&id={ID}");
        let page = format!("{ISSUER}/consent/{ID}");
        assert_eq!(attempt(&first, &page, FORM).unwrap(), "one-use");
        for changed in [
            first.replace("mas.", "other."),
            format!("{first}&id={ID}"),
            format!("{first}&scope=extra"),
            first.replace("continue_authorization_grant", "other"),
            first.replace(ID, "8A"),
            page.clone(),
        ] {
            assert!(matches!(
                attempt(&changed, &page, FORM),
                Err(Error::UnexpectedPage)
            ));
        }
        for changed in [
            page.replace("mas.", "other."),
            page.replace(ID, &"0".repeat(26)),
            format!("{page}?client_id=other"),
            format!("{page}#fragment"),
        ] {
            assert!(matches!(
                attempt(&first, &changed, FORM),
                Err(Error::UnexpectedPage)
            ));
        }
    }
    #[test]
    fn changed_form_never_yields_a_token() {
        let first = format!("{ISSUER}/login?kind=continue_authorization_grant&id={ID}");
        let page = format!("{ISSUER}/consent/{ID}");
        for changed in [
            FORM.replace("pending", "other"),
            FORM.replace(CALLBACK, &format!("{CALLBACK}/other")),
            FORM.replace("POST", "GET"),
            FORM.replace("<form ", r#"<form action="https://other.example" "#),
            FORM.replace("<button", r#"<button formaction="/other""#),
            FORM.replace("<button", "<button disabled"),
            FORM.replace("csrf", "scope"),
            FORM.replace("hidden", "text"),
            FORM.replace("<button", r#"<input name="scope"><button"#),
            FORM.replace(r#"name="csrf""#, r#"name="csrf" name="scope""#),
            FORM.replace(r#"method="POST""#, r#"method="POST" method="GET""#),
            FORM.replace("one-use", ""),
            FORM.repeat(2),
            format!("<script>{FORM}</script>"),
            format!("<textarea>{FORM}</textarea>"),
            format!("<template>{FORM}</template>"),
            FORM.replace("pending", "pending&amp;state=pending"),
        ] {
            assert!(
                matches!(attempt(&first, &page, &changed), Err(Error::UnexpectedPage)),
                "{changed}"
            );
        }
    }
}

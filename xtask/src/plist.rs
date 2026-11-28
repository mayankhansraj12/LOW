//! `Contents/Info.plist`: filled in from `apps/macos/Support/Info.plist.in`, then read back
//! with a small XML property-list reader to check that it says what the bundle needs.

/// The template, relative to the repository root.
pub const TEMPLATE: &str = "apps/macos/Support/Info.plist.in";

/// What the app's executable is called inside `Contents/MacOS`.
pub const EXECUTABLE: &str = "LOW";

/// The oldest macOS the app runs on (Observation needs 14).
pub const MIN_MACOS: &str = "14.0";

/// Replace each `@NAME@` in `template` with its value. A placeholder without a value is
/// an error, so a new one in the template cannot slip into a bundle unfilled.
pub fn fill(template: &str, values: &[(&str, &str)]) -> Result<String, String> {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find('@') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let name_len = after
            .find(|c: char| !(c.is_ascii_uppercase() || c == '_'))
            .unwrap_or(after.len());
        if name_len > 0 && after[name_len..].starts_with('@') {
            let name = &after[..name_len];
            let Some((_, value)) = values.iter().find(|(k, _)| *k == name) else {
                return Err(format!("{TEMPLATE}: no value for @{name}@"));
            };
            out.push_str(&escape(value));
            rest = &after[name_len + 1..];
        } else {
            out.push('@');
            rest = after;
        }
    }
    out.push_str(rest);
    Ok(out)
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// `CFBundleShortVersionString` and `CFBundleVersion` from a Cargo version: three
/// integers, without a pre-release or build suffix (`1.2.0-beta.1` gives `1.2.0`).
pub fn bundle_version(version: &str) -> Result<String, String> {
    let core = version.split(['-', '+']).next().unwrap_or_default();
    let parts: Vec<&str> = core.split('.').collect();
    let numeric = |p: &&str| !p.is_empty() && p.len() <= 9 && p.bytes().all(|b| b.is_ascii_digit());
    if parts.len() == 3 && parts.iter().all(numeric) {
        Ok(core.to_string())
    } else {
        Err(format!("`{version}` is not a version Info.plist can carry"))
    }
}

/// The plist for the app, checked.
pub fn info_plist(template: &str, bundle_id: &str, version: &str) -> Result<String, String> {
    let short = bundle_version(version)?;
    let xml = fill(
        template,
        &[
            ("BUNDLE_ID", bundle_id),
            ("VERSION", &short),
            ("BUILD", &short),
        ],
    )?;
    let plist = parse(&xml).map_err(|e| format!("{TEMPLATE}: {e}"))?;
    let expect = [
        ("CFBundleIdentifier", bundle_id),
        ("CFBundleExecutable", EXECUTABLE),
        ("CFBundlePackageType", "APPL"),
        ("CFBundleShortVersionString", &short),
        ("CFBundleVersion", &short),
        ("LSMinimumSystemVersion", MIN_MACOS),
    ];
    for (key, want) in expect {
        let got = plist.get(key).and_then(Value::as_str);
        if got != Some(want) {
            return Err(format!("{TEMPLATE}: {key} is {got:?}, expected {want:?}"));
        }
    }
    let url_types = plist.get("CFBundleURLTypes").and_then(Value::as_array);
    let schemes = url_types
        .unwrap_or_default()
        .iter()
        .filter_map(|t| t.get("CFBundleURLSchemes").and_then(Value::as_array))
        .flatten();
    if !schemes.filter_map(Value::as_str).any(|s| s == "low") {
        return Err(format!("{TEMPLATE}: the low:// URL scheme is not declared"));
    }
    Ok(xml)
}

/// A property-list value, as far as an app's Info.plist needs.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    String(String),
    Bool(bool),
    Integer(i64),
    Array(Vec<Value>),
    /// In file order.
    Dict(Vec<(String, Value)>),
}

impl Value {
    /// A dictionary's value for `key`.
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Dict(entries) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[Value]> {
        match self {
            Value::Array(items) => Some(items),
            _ => None,
        }
    }
}

/// Read an XML property list (`<plist><dict>...</dict></plist>`): dict, array, string,
/// integer, true and false; comments, the XML declaration and the DOCTYPE are skipped.
pub fn parse(xml: &str) -> Result<Value, String> {
    let mut p = Parser { s: xml, i: 0 };
    p.skip_misc()?;
    let root = p.open_tag()?;
    if root.name != "plist" || root.empty {
        return Err(format!("expected <plist>, found <{}>", root.name));
    }
    let value = p.value()?;
    p.close_tag("plist")?;
    p.skip_misc()?;
    if p.i < p.s.len() {
        return Err(format!("unexpected text after </plist> at byte {}", p.i));
    }
    Ok(value)
}

struct Parser<'a> {
    s: &'a str,
    i: usize,
}

struct Tag {
    name: String,
    /// `<name/>`
    empty: bool,
}

impl<'a> Parser<'a> {
    fn rest(&self) -> &'a str {
        &self.s[self.i..]
    }

    fn eat(&mut self, prefix: &str) -> bool {
        let found = self.rest().starts_with(prefix);
        if found {
            self.i += prefix.len();
        }
        found
    }

    /// Skip to just past `end`.
    fn skip_past(&mut self, end: &str, what: &str) -> Result<(), String> {
        match self.rest().find(end) {
            Some(n) => {
                self.i += n + end.len();
                Ok(())
            }
            None => Err(format!("unterminated {what}")),
        }
    }

    /// Whitespace, comments, `<?xml ...?>` and `<!DOCTYPE ...>`.
    fn skip_misc(&mut self) -> Result<(), String> {
        loop {
            let trimmed = self.rest().trim_start();
            self.i = self.s.len() - trimmed.len();
            if self.eat("<!--") {
                self.skip_past("-->", "comment")?;
            } else if self.eat("<?") {
                self.skip_past("?>", "XML declaration")?;
            } else if self.eat("<!") {
                self.skip_past(">", "DOCTYPE")?;
            } else {
                return Ok(());
            }
        }
    }

    fn open_tag(&mut self) -> Result<Tag, String> {
        if self.rest().starts_with("</") || !self.eat("<") {
            return Err(format!("expected an element at byte {}", self.i));
        }
        let end = self
            .rest()
            .find('>')
            .ok_or_else(|| "unterminated element".to_string())?;
        let inner = &self.rest()[..end];
        self.i += end + 1;
        let empty = inner.ends_with('/');
        let inner = inner.trim_end_matches('/');
        let name = inner
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .to_string();
        if name.is_empty() {
            return Err(format!("an element without a name at byte {}", self.i));
        }
        Ok(Tag { name, empty })
    }

    fn close_tag(&mut self, name: &str) -> Result<(), String> {
        self.skip_misc()?;
        let close = format!("</{name}>");
        if self.eat(&close) {
            Ok(())
        } else {
            Err(format!("expected {close} at byte {}", self.i))
        }
    }

    /// The text of an element up to its closing tag, with entities decoded.
    fn text(&mut self, name: &str) -> Result<String, String> {
        let close = format!("</{name}>");
        let end = self
            .rest()
            .find(&close)
            .ok_or_else(|| format!("<{name}> is not closed"))?;
        let raw = &self.rest()[..end];
        if raw.contains('<') {
            return Err(format!("<{name}> holds markup"));
        }
        let text = decode(raw)?;
        self.i += end + close.len();
        Ok(text)
    }

    fn value(&mut self) -> Result<Value, String> {
        self.skip_misc()?;
        let tag = self.open_tag()?;
        let leaf = |p: &mut Self| -> Result<String, String> {
            if tag.empty {
                Ok(String::new())
            } else {
                p.text(&tag.name)
            }
        };
        match tag.name.as_str() {
            "string" => Ok(Value::String(leaf(self)?)),
            "true" | "false" => {
                if !tag.empty {
                    self.close_tag(&tag.name)?;
                }
                Ok(Value::Bool(tag.name == "true"))
            }
            "integer" => {
                let text = leaf(self)?;
                text.trim()
                    .parse()
                    .map(Value::Integer)
                    .map_err(|_| format!("`{text}` is not an integer"))
            }
            "array" => {
                let mut items = Vec::new();
                if !tag.empty {
                    loop {
                        self.skip_misc()?;
                        if self.eat("</array>") {
                            break;
                        }
                        items.push(self.value()?);
                    }
                }
                Ok(Value::Array(items))
            }
            "dict" => {
                let mut entries: Vec<(String, Value)> = Vec::new();
                if !tag.empty {
                    loop {
                        self.skip_misc()?;
                        if self.eat("</dict>") {
                            break;
                        }
                        let key = self.open_tag()?;
                        if key.name != "key" || key.empty {
                            return Err(format!("expected <key> in a dict, found <{}>", key.name));
                        }
                        let key = self.text("key")?;
                        if entries.iter().any(|(k, _)| *k == key) {
                            return Err(format!("the key {key} appears twice"));
                        }
                        let value = self.value()?;
                        entries.push((key, value));
                    }
                }
                Ok(Value::Dict(entries))
            }
            other => Err(format!("<{other}> is not supported here")),
        }
    }
}

/// The five XML entities and numeric character references.
fn decode(raw: &str) -> Result<String, String> {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        let semi = after
            .find(';')
            .ok_or_else(|| format!("a bare & in `{raw}`"))?;
        let entity = &after[..semi];
        let c = match entity {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            _ => {
                let code = if let Some(hex) = entity.strip_prefix("#x") {
                    u32::from_str_radix(hex, 16).ok()
                } else if let Some(dec) = entity.strip_prefix('#') {
                    dec.parse().ok()
                } else {
                    None
                };
                code.and_then(char::from_u32)
                    .ok_or_else(|| format!("unknown entity &{entity};"))?
            }
        };
        out.push(c);
        rest = &after[semi + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const REAL_TEMPLATE: &str = include_str!("../../apps/macos/Support/Info.plist.in");

    #[test]
    fn fill_replaces_every_placeholder_and_escapes() {
        let out = fill(
            "<a>@X@</a><b>@LONG_NAME@ @X@</b>",
            &[("X", "1 & 2"), ("LONG_NAME", "y")],
        );
        assert_eq!(out.unwrap(), "<a>1 &amp; 2</a><b>y 1 &amp; 2</b>");
        // Not placeholders: a lone @, lower case, an e-mail address.
        let plain = "a@b.c @ @lower@ @@";
        assert_eq!(fill(plain, &[]).unwrap(), plain);
    }

    #[test]
    fn fill_refuses_a_placeholder_it_has_no_value_for() {
        let err = fill("<string>@NEW_KEY@</string>", &[("X", "1")]).unwrap_err();
        assert!(err.contains("@NEW_KEY@"), "{err}");
    }

    #[test]
    fn bundle_versions() {
        assert_eq!(bundle_version("0.1.0").unwrap(), "0.1.0");
        assert_eq!(bundle_version("12.30.4-beta.1").unwrap(), "12.30.4");
        assert_eq!(bundle_version("1.2.3+build.5").unwrap(), "1.2.3");
        for bad in ["1.2", "1.2.3.4", "v1.2.3", "1.x.3", "", "1..3"] {
            assert!(bundle_version(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_template_makes_the_plist_the_app_needs() {
        let xml = info_plist(REAL_TEMPLATE, "io.github.someone.low", "0.4.2-rc.1").unwrap();
        assert!(!xml.contains('@'), "every placeholder is filled");
        let p = parse(&xml).unwrap();
        let s = |k: &str| {
            p.get(k)
                .and_then(Value::as_str)
                .unwrap_or_else(|| panic!("{k}"))
        };
        assert_eq!(s("CFBundleIdentifier"), "io.github.someone.low");
        assert_eq!(s("CFBundleExecutable"), "LOW");
        assert_eq!(s("CFBundleName"), "LOW");
        assert_eq!(s("CFBundlePackageType"), "APPL");
        assert_eq!(s("CFBundleShortVersionString"), "0.4.2");
        assert_eq!(s("CFBundleVersion"), "0.4.2");
        assert_eq!(s("CFBundleIconFile"), "AppIcon");
        assert_eq!(s("LSMinimumSystemVersion"), "14.0");
        assert_eq!(
            s("LSApplicationCategoryType"),
            "public.app-category.developer-tools"
        );
        assert_eq!(p.get("NSHighResolutionCapable"), Some(&Value::Bool(true)));
        for key in [
            "NSDesktopFolderUsageDescription",
            "NSDocumentsFolderUsageDescription",
            "NSDownloadsFolderUsageDescription",
        ] {
            assert!(s(key).starts_with("LOW "), "{key} says who asks");
        }
        let url_types = p.get("CFBundleURLTypes").and_then(Value::as_array).unwrap();
        let schemes = url_types[0]
            .get("CFBundleURLSchemes")
            .and_then(Value::as_array);
        assert_eq!(schemes, Some(&[Value::String("low".into())][..]));
    }

    #[test]
    fn info_plist_rejects_a_template_that_lost_a_key() {
        // A Windows checkout may have CRLF line ends.
        let template = REAL_TEMPLATE.replace("\r\n", "\n");
        let broken = template.replace(
            "<key>CFBundleExecutable</key>\n\t<string>LOW</string>",
            "<key>CFBundleExecutable</key>\n\t<string>LowApp</string>",
        );
        assert_ne!(broken, template, "the test edits the template");
        let err = info_plist(&broken, "a.b", "0.1.0").unwrap_err();
        assert!(err.contains("CFBundleExecutable"), "{err}");
    }

    #[test]
    fn parse_reads_nested_values_entities_and_comments() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<!-- a comment -->
<plist version="1.0">
<dict>
	<key>Name</key>
	<string>A &amp; B &lt;&#x263A;&#65;&gt;</string>
	<key>Empty</key>
	<string/>
	<key>On</key>
	<true/>
	<key>Off</key>
	<false></false>
	<key>Count</key>
	<integer> -3 </integer>
	<key>List</key>
	<array>
		<dict>
			<key>Inner</key>
			<array/>
		</dict>
		<string>x</string>
	</array>
	<key>Nothing</key>
	<dict/>
</dict>
</plist>
"#;
        let p = parse(xml).unwrap();
        assert_eq!(
            p.get("Name").and_then(Value::as_str),
            Some("A & B <\u{263A}A>")
        );
        assert_eq!(p.get("Empty").and_then(Value::as_str), Some(""));
        assert_eq!(p.get("On"), Some(&Value::Bool(true)));
        assert_eq!(p.get("Off"), Some(&Value::Bool(false)));
        assert_eq!(p.get("Count"), Some(&Value::Integer(-3)));
        let list = p.get("List").and_then(Value::as_array).unwrap();
        assert_eq!(list[0].get("Inner"), Some(&Value::Array(vec![])));
        assert_eq!(list[1], Value::String("x".into()));
        assert_eq!(p.get("Nothing"), Some(&Value::Dict(vec![])));
        assert_eq!(p.get("Missing"), None);
    }

    #[test]
    fn parse_rejects_broken_plists() {
        let wrap = |body: &str| format!("<plist version=\"1.0\">{body}</plist>");
        for (body, why) in [
            ("<dict><key>A</key></dict>", "a key without a value"),
            ("<dict><string>A</string></dict>", "a value without a key"),
            ("<dict><key>A</key><string>x</string>", "an unclosed dict"),
            (
                "<dict><key>A</key><string>x</string><key>A</key><true/></dict>",
                "a repeated key",
            ),
            (
                "<dict><key>A</key><real>1.5</real></dict>",
                "an element it does not read",
            ),
            ("<string>a & b</string>", "a bare ampersand"),
            ("<string>&nope;</string>", "an unknown entity"),
            ("<integer>x</integer>", "a bad integer"),
            ("<string>a<b/></string>", "markup in a string"),
        ] {
            assert!(parse(&wrap(body)).is_err(), "{why}: {body}");
        }
        assert!(parse("<dict></dict>").is_err(), "no <plist>");
        assert!(
            parse(&format!("{}<x/>", wrap("<true/>"))).is_err(),
            "text after </plist>"
        );
        assert!(parse("<plist><true/>").is_err(), "no </plist>");
    }
}

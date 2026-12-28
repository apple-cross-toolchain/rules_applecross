//! How deep an XML text may be nested. The parser calls itself for each
//! element inside another, so a text of nothing but nested ones uses up its
//! stack, which ends the process without an error.

/// The most that is taken. The deepest of 4,373 SVGs of public apps has 10
/// levels, XMP about as many, and 1,000 fit a thread's stack of 2 MB.
const MOST: usize = 100;

/// An error for a text with elements nested deeper than [`MOST`]. Only as
/// exact as the parser needs, which stops at what isn't well-formed.
pub fn check_depth(text: &str) -> Result<(), String> {
    let mut t = text;
    // How deep it is, and how many levels its entities may add wherever they
    // are used: a tag of theirs is one at most, as none holds itself.
    let (mut depth, mut added) = (0usize, 0);
    while let Some(at) = t.find('<') {
        t = &t[at..];
        // What may hold tags that aren't any.
        let other = [("<!--", "-->"), ("<![CDATA[", "]]>"), ("<?", "?>")].into_iter().find(|o| t.starts_with(o.0));
        if let Some((start, end)) = other {
            let Some(e) = t[start.len()..].find(end) else { break };
            t = &t[start.len() + e + end.len()..];
            continue;
        }
        let mut quote = None;
        let mut inside = 0;
        let end = t.bytes().position(|b| {
            match quote {
                Some(q) if q == b => quote = None,
                None if b == b'"' || b == b'\'' => quote = Some(b),
                _ => inside += usize::from(quote.is_some() && b == b'<'),
            }
            quote.is_none() && b == b'>'
        });
        // In a DOCTYPE's comment a quote needn't be one: what is after it may
        // be elements, up to the end of the text.
        if t.starts_with("<!") {
            added += inside;
        }
        let Some(end) = end.filter(|_| depth + added <= MOST) else { break };
        if t.starts_with("</") {
            depth = depth.saturating_sub(1);
        } else if !t.starts_with("<!") && t.as_bytes()[end - 1] != b'/' {
            depth += 1;
        }
        t = &t[end..];
        if depth > MOST {
            break;
        }
    }
    if depth + added > MOST {
        return Err(format!("nested more than {MOST} deep, which is not supported by this actool"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn depth_is_that_of_the_elements() {
        let nested = |n: usize| format!("{}{}", "<g a='>'>".repeat(n), "</g>".repeat(n));
        assert!(check_depth(&nested(100)).is_ok());
        assert!(check_depth(&nested(101)).unwrap_err().contains("nested more than 100 deep"));
        assert!(check_depth(&"<!--<a>--><?b <a> ?><![CDATA[<a>]]><a b='>'/><a></a>".repeat(2000)).is_ok());
        // Ends that aren't any.
        for deep in ["<a>", "<a><!--></a>-->", "<a b=\"/>\">", "<a b='\"'><![CDATA[</a>]]>", "<a><?b </a>?>", "<a><!--</a>--><b/>"] {
            assert!(check_depth(&deep.repeat(101)).is_err(), "{deep}");
            assert!(check_depth(&deep.repeat(100)).is_ok(), "{deep}");
        }
        for cut in ["<", "<a", "<!--", "<![CDATA[", "<?", "<a b='", "</", "<!DOCTYPE a [", ">", ""] {
            assert!(check_depth(cut).is_ok(), "{cut}");
        }
    }

    /// Entities are used in one another, and a deep one is no text's own.
    #[test]
    fn entities_count() {
        let plain = "<!DOCTYPE svg [<!ENTITY ns 'http://www.w3.org/2000/svg'>]><svg xmlns='&ns;'>".to_string() + &"<g></g>".repeat(5000);
        assert!(check_depth(&plain).is_ok());
        let of = |n: usize| format!("<!DOCTYPE svg [<!ENTITY a '{}{}'>]><svg>&a;</svg>", "<g>".repeat(n), "</g>".repeat(n));
        assert!(check_depth(&of(49)).is_ok());
        assert!(check_depth(&of(50)).is_err());
        for hidden in ["<!DOCTYPE svg [<!-- ' -->]>", "<!DOCTYPE svg [<!-- it's --><!ENTITY a 'b'>]>", "<!DOCTYPE svg [<?a \"?>]>"] {
            for end in ["", "'", "\""] {
                assert!(check_depth(&format!("{hidden}<svg>{}{end}", "<g>".repeat(101))).is_err(), "{hidden} {end}");
            }
        }
    }

    /// The deepest that are taken don't use up a test's stack of 2 MB, and
    /// deeper ones are errors where SVGs are read.
    #[test]
    fn deep_svgs_are_errors() {
        let svg = |n: usize| format!("<svg xmlns='http://www.w3.org/2000/svg' width='8' height='8'>{}<path d='M0 0h8v8z'/>{}</svg>", "<g>".repeat(n), "</g>".repeat(n));
        assert_eq!(crate::icon::svg_size(svg(99).as_bytes()), Ok((8.0, 8.0)));
        assert!(crate::icon::svg_size(svg(100_000).as_bytes()).unwrap_err().contains("nested more than 100 deep"));
    }
}

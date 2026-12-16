use super::*;

fn parse(input: &str) -> Element {
    parse_document("test.xml", input).expect("解析 XML")
}

#[test]
fn parses_elements_attributes_text_comments_and_entities() {
    let root = parse(
        "<?xml version=\"1.0\"?>\n<!-- note -->\n<root a=\"1 &amp; 2\" b='x'>\n  <item id=\"A\">hello &lt;world&gt; &#x4E2D;</item>\n  <empty/>\n</root>",
    );
    assert_eq!(root.name, "root");
    assert_eq!(root.attr("a"), Some("1 & 2"));
    assert_eq!(root.attr("b"), Some("x"));
    let items = root.child_elements().collect::<Vec<_>>();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].name, "item");
    assert_eq!(items[0].attr("id"), Some("A"));
    assert_eq!(items[0].direct_text(), Some("hello <world> 中"));
    assert_eq!(items[1].name, "empty");
    assert!(items[1].children.is_empty());
}

#[test]
fn parses_cdata_doctype_and_preserves_mixed_content() {
    let root = parse(
        "<!DOCTYPE root [<!ELEMENT root ANY>]><root><p>Hello <b>world</b> <![CDATA[<x>]]></p></root>",
    );
    let p = root.child_elements().next().expect("p");
    assert_eq!(p.name, "p");
    assert!(pretty_xml(&root, 2).contains("<p>Hello <b>world</b> &lt;x&gt;</p>"));
}

#[test]
fn rejects_malformed_xml_with_line_and_column() {
    let cases = [
        "",
        "<root>",
        "<root></other>",
        "<root><a></root>",
        "<root a=\"1\" a=\"2\"/>",
        "<root>&unknown;</root>",
        "<root><a/></root><extra/>",
        "<root><!-- a -- b --></root>",
        "<?xml version=\"1.0\"?>",
    ];
    for bad in cases {
        let err = parse_document("bad.xml", bad).expect_err("应解析失败");
        assert_eq!(err.exit_code().as_i32(), 4, "{bad:?}");
        assert_eq!(err.code(), Some("xml.invalid-syntax"), "{bad:?}");
    }
    let err = parse_document("bad.xml", "<root>\n  <a>\n</root>").expect_err("行号");
    assert!(err.to_string().contains("第 3 行"), "{err}");
}

#[test]
fn pretty_and_minify_match_expected_format() {
    let root = parse("<root>\n  <item id=\"1\"> text </item>\n  <empty>   </empty>\n</root>");
    assert_eq!(
        pretty_xml(&root, 2),
        "<root>\n  <item id=\"1\"> text </item>\n  <empty>   </empty>\n</root>"
    );
    assert_eq!(
        minify_xml(&root),
        "<root><item id=\"1\"> text </item><empty /></root>"
    );
    assert_eq!(
        pretty_xml(&parse("<a b=\"&quot;\">&amp;&lt;</a>"), 4),
        "<a b=\"&quot;\">&amp;&lt;</a>"
    );
}

#[test]
fn extract_supports_descendant_attribute_and_predicates() {
    let root = parse(
        "<root><item id=\"1\"><title> One </title></item><item id=\"2\"><title>Two</title></item><empty/></root>",
    );
    assert_eq!(
        extract_xml(&root, ".//item/@id").expect("属性"),
        vec!["1", "2"]
    );
    assert_eq!(
        extract_xml(&root, ".//item/title").expect("文本"),
        vec!["One", "Two"]
    );
    assert_eq!(
        extract_xml(&root, "/root/item[1]/@id").expect("位置"),
        vec!["1"]
    );
    assert_eq!(
        extract_xml(&root, ".//item[@id='2']/@id").expect("属性谓词"),
        vec!["2"]
    );
    assert_eq!(
        extract_xml(&root, ".//item[last()]/title").expect("last"),
        vec!["Two"]
    );
    assert_eq!(
        extract_xml(&root, ".//missing").expect("无命中"),
        Vec::<String>::new()
    );
    assert_eq!(extract_xml(&root, ".//empty").expect("空文本"), vec![""]);
    assert_eq!(
        extract_xml(&root, ".//item[@missing]").expect("HasAttr"),
        Vec::<String>::new()
    );
}

#[test]
fn extract_rejects_invalid_xpath() {
    let root = parse("<root><item id=\"1\"/></root>");
    for bad in [
        "",
        ".//item/@",
        ".//item[",
        ".//item[]",
        ".//item[foo]",
        ".//..",
        "item/",
    ] {
        let err = extract_xml(&root, bad).expect_err("应报 XPath 错误");
        assert_eq!(err.exit_code().as_i32(), 4, "{bad:?}");
        assert_eq!(err.code(), Some("xml.invalid-xpath"), "{bad:?}");
    }
}

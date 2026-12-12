//! tree-sitter 通用节点工具（Python / JavaScript 共用）。

use std::collections::HashMap;

use tree_sitter::Node;

pub fn node_text(node: Node<'_>, source: &str) -> String {
    node.utf8_text(source.as_bytes()).unwrap_or("").to_owned()
}

pub fn children(node: Node<'_>) -> Vec<Node<'_>> {
    (0..node.child_count()).filter_map(|i| node.child(i)).collect()
}

pub fn collect_nodes<'tree>(node: Node<'tree>, kinds: &[&str], out: &mut Vec<Node<'tree>>) {
    if kinds.contains(&node.kind()) {
        out.push(node);
    }
    for child in children(node) {
        collect_nodes(child, kinds, out);
    }
}

fn strip_outer_quotes(text: &str) -> String {
    let text = text.trim();
    if text.len() >= 2 {
        let first = text.chars().next().unwrap();
        let last = text.chars().last().unwrap();
        if (first == '"' || first == '\'' || first == '`') && first == last {
            return text[1..text.len() - 1].to_owned();
        }
    }
    text.to_owned()
}

/// 从字面量节点提取字符串；标识符 / 模板插值转为 `{{var}}` 占位符。
pub fn string_literal(node: Node<'_>, source: &str) -> Option<String> {
    match node.kind() {
        "string" => {
            let whole = node_text(node, source);
            let is_fstring = whole.starts_with('f') || whole.starts_with('F');
            let mut value = String::new();
            let mut found_content = false;
            for child in children(node) {
                match child.kind() {
                    "string_content" | "string_fragment" => {
                        value.push_str(&node_text(child, source));
                        found_content = true;
                    }
                    "interpolation" if is_fstring => {
                        let expr = node_text(child, source);
                        let expr = expr.trim().trim_start_matches('{').trim_end_matches('}').trim();
                        value.push_str(&format!("{{{{{expr}}}}}"));
                        found_content = true;
                    }
                    _ => {}
                }
            }
            if found_content {
                Some(value)
            } else {
                Some(strip_outer_quotes(&whole))
            }
        }
        "template_string" => {
            let mut value = String::new();
            for child in children(node) {
                match child.kind() {
                    "string_fragment" => value.push_str(&node_text(child, source)),
                    "template_substitution" => {
                        let expr = node_text(child, source);
                        let expr = expr
                            .trim()
                            .trim_start_matches("${")
                            .trim_end_matches('}')
                            .trim();
                        value.push_str(&format!("{{{{{expr}}}}}"));
                    }
                    _ => {}
                }
            }
            Some(value)
        }
        "identifier" => Some(format!("{{{{{}}}}}", node_text(node, source))),
        "statement_identifier" | "shorthand_property_identifier" => {
            Some(format!("{{{{{}}}}}", node_text(node, source)))
        }
        _ => {
            let text = node_text(node, source);
            if text.is_empty() {
                None
            } else {
                Some(strip_outer_quotes(&text))
            }
        }
    }
}

pub fn scalar(node: Node<'_>, source: &str) -> String {
    string_literal(node, source).unwrap_or_else(|| node_text(node, source))
}

/// 收集顶层字面量变量绑定（如 `url = "..."` / `const headers = {...}`）。
pub fn bindings<'tree>(root: Node<'tree>, source: &str) -> HashMap<String, Node<'tree>> {
    let mut nodes = Vec::new();
    collect_nodes(root, &["assignment", "variable_declarator"], &mut nodes);
    let mut out = HashMap::new();
    for node in nodes {
        let (name, value) = if node.kind() == "assignment" {
            (node.child_by_field_name("left"), node.child_by_field_name("right"))
        } else {
            (node.child_by_field_name("name"), node.child_by_field_name("value"))
        };
        if let (Some(name), Some(value)) = (name, value) {
            if name.kind() == "identifier" {
                out.insert(node_text(name, source), value);
            }
        }
    }
    out
}

/// 若节点是已绑定的变量标识符，则替换为其赋值节点（仅展开一层）。
pub fn resolve_node<'tree>(
    node: Node<'tree>,
    bindings: &HashMap<String, Node<'tree>>,
    source: &str,
) -> Node<'tree> {
    if node.kind() == "identifier" {
        if let Some(value) = bindings.get(&node_text(node, source)) {
            return *value;
        }
    }
    node
}

/// 解析 `{ "key": value, key2: 'value2' }` 形式的字典 / 对象。
pub fn dict_pairs(node: Node<'_>, source: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for child in children(node) {
        if child.kind() != "pair" {
            continue;
        }
        let Some(key_node) = child.child_by_field_name("key") else { continue };
        let Some(value_node) = child.child_by_field_name("value") else { continue };
        let key = string_literal(key_node, source).unwrap_or_else(|| node_text(key_node, source));
        out.push((key, scalar(value_node, source)));
    }
    out
}

/// 拆解调用参数：返回 (函数文本, 位置参数, 关键字参数)。
pub fn call_parts<'tree>(
    call: Node<'tree>,
    source: &str,
) -> (String, Vec<Node<'tree>>, Vec<(String, Node<'tree>)>) {
    let function = call
        .child_by_field_name("function")
        .map(|node| node_text(node, source))
        .unwrap_or_default();
    let arguments = call
        .child_by_field_name("arguments")
        .or_else(|| children(call).into_iter().find(|n| n.kind() == "argument_list"));

    let mut positional = Vec::new();
    let mut keyword = Vec::new();
    if let Some(args) = arguments {
        for child in children(args) {
            match child.kind() {
                "keyword_argument" => {
                    let name = child
                        .child_by_field_name("name")
                        .map(|n| node_text(n, source))
                        .or_else(|| {
                            children(child)
                                .first()
                                .map(|n| strip_outer_quotes(&node_text(*n, source)))
                        })
                        .unwrap_or_default();
                    if let Some(value) = child.child_by_field_name("value") {
                        keyword.push((name, value));
                    }
                }
                "(" | ")" | "," => {}
                _ => positional.push(child),
            }
        }
    }
    (function, positional, keyword)
}

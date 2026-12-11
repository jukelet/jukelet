//! Keeps the Rust traits in step with the WIT contract (ADR 0027).
//!
//! The contract is `wit/plugin.wit`. The traits and types of this crate are written by hand, one module per
//! WIT interface. This test parses both and compares them: every function with its parameters and result, and
//! every record, enum, variant and type alias with its fields or cases, by name and by type, in both
//! directions. A function added to the WIT without a trait method fails here, and so does the reverse.
//!
//! What it cannot see is meaning: two sides that agree on `play: u64` agree on nothing about what the number
//! is. And it does not replace building a component against the WIT, which sandboxed hosting will add.

use std::collections::BTreeSet;
use std::path::Path;
use syn::{FnArg, GenericArgument, Item, Pat, PathArguments, ReturnType, TraitItem};
use wit_parser::{Resolve, Type, TypeDefKind};

/// The interfaces of the contract; each has the module `src/<name with underscores>.rs`.
const INTERFACES: [&str; 8] = [
    "types",
    "source",
    "tree-provider",
    "output",
    "surface",
    "host-events",
    "integration",
    "host-api",
];

/// Methods of a trait that stand for a world rather than a function of its interface, each with the trait it is of:
/// a linked source hands over its tree with `tree`, where a sandboxed one is built for the world `tree-source-plugin`
/// (ADR 0032). Such a method has a body, which gives what a plugin without it offers.
const OF_A_WORLD: [(&str, &str); 1] = [("source", "tree")];

#[test]
fn the_rust_traits_match_the_wit_contract() {
    let mut resolve = Resolve::default();
    let package = resolve
        .push_str("plugin.wit", jukelet_plugin_api::WIT)
        .expect("the contract is valid WIT");
    let package = &resolve.packages[package];

    let version = package
        .name
        .version
        .as_ref()
        .expect("the package has a version");
    assert_eq!(package.name.namespace, "jukelet");
    assert_eq!(package.name.name, "plugin");
    assert_eq!(version.to_string(), jukelet_plugin_api::VERSION);

    let declared: BTreeSet<&str> = package.interfaces.keys().map(String::as_str).collect();
    assert_eq!(
        declared,
        BTreeSet::from(INTERFACES),
        "every interface of the WIT has a module"
    );

    for name in INTERFACES {
        let from_wit = describe_wit(&resolve, package.interfaces[name]);
        let file = format!("src/{}.rs", name.replace('-', "_"));
        let source = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(&file))
            .unwrap_or_else(|error| panic!("{file}: {error}"));
        let from_rust = describe_rust(name, &source);
        assert_eq!(
            from_rust.join("\n"),
            from_wit.join("\n"),
            "{file} (left) differs from `interface {name}` in wit/plugin.wit (right)"
        );
    }
}

// --- The WIT side -----------------------------------------------------------------------------------------

fn describe_wit(resolve: &Resolve, interface: wit_parser::InterfaceId) -> Vec<String> {
    let interface = &resolve.interfaces[interface];
    let mut lines = Vec::new();
    for (name, &id) in &interface.types {
        let definition = &resolve.types[id];
        let text = |ty: &Type| wit_type(resolve, ty);
        match &definition.kind {
            // `use other.{name}` appears as an alias of the type with the same name; it is declared elsewhere.
            TypeDefKind::Type(Type::Id(other))
                if resolve.types[*other].name.as_deref() == Some(name) => {}
            TypeDefKind::Type(aliased) => lines.push(format!("type {name} = {}", text(aliased))),
            TypeDefKind::Record(record) => {
                let fields: Vec<String> = record
                    .fields
                    .iter()
                    .map(|field| format!("{}: {}", field.name, text(&field.ty)))
                    .collect();
                lines.push(format!("record {name} {{ {} }}", fields.join(", ")));
            }
            TypeDefKind::Enum(cases) => {
                let cases: Vec<&str> = cases.cases.iter().map(|case| case.name.as_str()).collect();
                lines.push(format!("enum {name} {{ {} }}", cases.join(", ")));
            }
            TypeDefKind::Variant(variant) => {
                let cases: Vec<String> = variant
                    .cases
                    .iter()
                    .map(|case| match &case.ty {
                        Some(ty) => format!("{}({})", case.name, text(ty)),
                        None => case.name.clone(),
                    })
                    .collect();
                lines.push(format!("variant {name} {{ {} }}", cases.join(", ")));
            }
            other => panic!(
                "`{name}`: this check does not know {} yet; teach it",
                other.as_str()
            ),
        }
    }
    for (name, function) in &interface.functions {
        let parameters: Vec<String> = function
            .params
            .iter()
            .map(|parameter| format!("{}: {}", parameter.name, wit_type(resolve, &parameter.ty)))
            .collect();
        let result = function
            .result
            .as_ref()
            .map_or("_".to_owned(), |ty| wit_type(resolve, ty));
        lines.push(format!(
            "func {name}({}) -> {result}",
            parameters.join(", ")
        ));
    }
    lines.sort();
    lines
}

fn wit_type(resolve: &Resolve, ty: &Type) -> String {
    let Type::Id(id) = ty else {
        return match ty {
            Type::Bool => "bool",
            Type::U8 => "u8",
            Type::U16 => "u16",
            Type::U32 => "u32",
            Type::U64 => "u64",
            Type::S64 => "s64",
            Type::String => "string",
            other => panic!("this check does not know the type {other:?} yet; teach it"),
        }
        .to_owned();
    };
    let definition = &resolve.types[*id];
    if let Some(name) = &definition.name {
        return name.clone();
    }
    let inner = |ty: &Option<Type>| {
        ty.as_ref()
            .map_or("_".to_owned(), |ty| wit_type(resolve, ty))
    };
    match &definition.kind {
        TypeDefKind::List(element) => format!("list<{}>", wit_type(resolve, element)),
        TypeDefKind::Option(some) => format!("option<{}>", wit_type(resolve, some)),
        TypeDefKind::Result(result) => {
            format!("result<{}, {}>", inner(&result.ok), inner(&result.err))
        }
        other => panic!(
            "this check does not know anonymous {} yet; teach it",
            other.as_str()
        ),
    }
}

// --- The Rust side ----------------------------------------------------------------------------------------

fn describe_rust(interface: &str, source: &str) -> Vec<String> {
    let file = syn::parse_file(source).expect("the module is valid Rust");
    let mut lines = Vec::new();
    for item in &file.items {
        match item {
            Item::Use(_) => {}
            Item::Type(alias) => lines.push(format!(
                "type {} = {}",
                kebab(&alias.ident),
                rust_type(&alias.ty)
            )),
            Item::Struct(record) => {
                let fields: Vec<String> = record
                    .fields
                    .iter()
                    .map(|field| {
                        format!(
                            "{}: {}",
                            kebab(field.ident.as_ref().unwrap()),
                            rust_type(&field.ty)
                        )
                    })
                    .collect();
                lines.push(format!(
                    "record {} {{ {} }}",
                    kebab(&record.ident),
                    fields.join(", ")
                ));
            }
            Item::Enum(choice) => {
                let plain = choice
                    .variants
                    .iter()
                    .all(|variant| variant.fields.is_empty());
                let cases: Vec<String> = choice
                    .variants
                    .iter()
                    .map(|variant| match variant.fields.iter().next() {
                        Some(field) => {
                            format!("{}({})", kebab(&variant.ident), rust_type(&field.ty))
                        }
                        None => kebab(&variant.ident),
                    })
                    .collect();
                let kind = if plain { "enum" } else { "variant" };
                lines.push(format!(
                    "{kind} {} {{ {} }}",
                    kebab(&choice.ident),
                    cases.join(", ")
                ));
            }
            Item::Trait(interface_trait) => {
                assert_eq!(
                    kebab(&interface_trait.ident),
                    interface,
                    "the trait is named after the interface"
                );
                for item in &interface_trait.items {
                    let TraitItem::Fn(method) = item else {
                        panic!("the trait of `{interface}` has something that is not a function")
                    };
                    let name = kebab(&method.sig.ident);
                    if OF_A_WORLD.contains(&(interface, name.as_str())) {
                        assert!(
                            method.default.is_some(),
                            "`{name}` of `{interface}` gives what a plugin without it offers"
                        );
                        continue;
                    }
                    let parameters: Vec<String> = method
                        .sig
                        .inputs
                        .iter()
                        .filter_map(|input| match input {
                            FnArg::Receiver(_) => None,
                            FnArg::Typed(typed) => {
                                let Pat::Ident(name) = &*typed.pat else {
                                    panic!("a parameter without a name")
                                };
                                Some(format!("{}: {}", kebab(&name.ident), rust_type(&typed.ty)))
                            }
                        })
                        .collect();
                    let result = match &method.sig.output {
                        ReturnType::Default => "_".to_owned(),
                        ReturnType::Type(_, ty) => rust_type(ty),
                    };
                    lines.push(format!(
                        "func {}({}) -> {result}",
                        kebab(&method.sig.ident),
                        parameters.join(", ")
                    ));
                }
            }
            _ => panic!("`src` of `{interface}` has an item the contract has no place for"),
        }
    }
    lines.sort();
    lines
}

/// A Rust type as the WIT would write it.
fn rust_type(ty: &syn::Type) -> String {
    match ty {
        syn::Type::Tuple(tuple) if tuple.elems.is_empty() => "_".to_owned(),
        syn::Type::Path(path) => {
            let last = path.path.segments.last().expect("a type has a name");
            let arguments: Vec<String> = match &last.arguments {
                PathArguments::AngleBracketed(list) => list
                    .args
                    .iter()
                    .map(|argument| match argument {
                        GenericArgument::Type(ty) => rust_type(ty),
                        _ => panic!("the contract has no lifetimes or constants"),
                    })
                    .collect(),
                _ => Vec::new(),
            };
            match (last.ident.to_string().as_str(), arguments.as_slice()) {
                ("String", []) => "string".to_owned(),
                ("bool" | "u8" | "u16" | "u32" | "u64", []) => last.ident.to_string(),
                ("i64", []) => "s64".to_owned(),
                ("Vec", [element]) => format!("list<{element}>"),
                ("Option", [some]) => format!("option<{some}>"),
                ("Result", [ok, error]) => format!("result<{ok}, {error}>"),
                (_, []) => kebab(&last.ident),
                (name, _) => {
                    panic!("this check does not know the generic type {name} yet; teach it")
                }
            }
        }
        _ => panic!("the contract has no place for this kind of type"),
    }
}

/// `PlayRequest`, `play_request` and `PLAY_REQUEST` are all `play-request`.
fn kebab(ident: &syn::Ident) -> String {
    let text = ident.to_string();
    let mut kebab = String::new();
    for (index, character) in text.chars().enumerate() {
        if character == '_' {
            kebab.push('-');
        } else if character.is_uppercase() {
            if index > 0 && !kebab.ends_with('-') {
                kebab.push('-');
            }
            kebab.extend(character.to_lowercase());
        } else {
            kebab.push(character);
        }
    }
    kebab
}

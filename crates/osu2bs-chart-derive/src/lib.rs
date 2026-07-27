use proc_macro::TokenStream;
use quote::quote;
use syn::{parse_macro_input, Data, DeriveInput, Fields, Lit, Meta};

/// 为结构体生成 `description()` 函数。
///
/// `description()` 返回 `&'static [(&'static str, &'static str)]`，
/// 每个元素是 (字段名, 该字段的文档注释摘要)。
#[proc_macro_derive(ParamsDescription)]
pub fn derive_params_description(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    let struct_name = &input.ident;

    let fields = match &input.data {
        Data::Struct(ds) => match &ds.fields {
            Fields::Named(nf) => &nf.named,
            _ => panic!("ParamsDescription 仅支持具名字段的结构体"),
        },
        _ => panic!("ParamsDescription 仅支持 struct"),
    };

    let items: Vec<_> = fields
        .iter()
        .map(|field| {
            let field_name = field.ident.as_ref().unwrap().to_string();
            let doc = extract_doc(&field.attrs);
            let desc = doc.unwrap_or_else(|| String::from("（无说明）"));
            quote! { (#field_name, #desc) }
        })
        .collect();

    let expanded = quote! {
        impl #struct_name {
            /// 返回所有可调参数的名-说明对。
            pub fn description() -> &'static [(&'static str, &'static str)] {
                &[ #(#items),* ]
            }
        }
    };

    TokenStream::from(expanded)
}

/// 从属性列表中提取文档注释（`#[doc = "…"]`），取所有行合并为一行返回。
fn extract_doc(attrs: &[syn::Attribute]) -> Option<String> {
    use syn::Expr;

    let mut lines: Vec<String> = Vec::new();
    for attr in attrs {
        if attr.path().is_ident("doc") {
            if let Meta::NameValue(nv) = &attr.meta {
                if let Expr::Lit(el) = &nv.value {
                    if let Lit::Str(s) = &el.lit {
                        let val = s.value();
                        if !val.trim().is_empty() {
                            lines.push(val.trim().to_string());
                        }
                    }
                }
            }
        }
    }
    if lines.is_empty() {
        None
    } else {
        Some(lines.join(" "))
    }
}
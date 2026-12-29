//! Pack long, static UI literals at compile time. Named display slots use a
//! compact index table so runtime values are never parsed as template markup.

use flate2::Compression;
use flate2::write::DeflateEncoder;
use proc_macro::TokenStream;
use quote::quote;
use std::io::Write;
use syn::parse::{Parse, ParseStream};
use syn::{Expr, Ident, LitByteStr, LitStr, Result, Token, parse_macro_input};

fn compress(literal: &LitStr, text: &str) -> LitByteStr {
    let mut encoder = DeflateEncoder::new(Vec::new(), Compression::best());
    encoder.write_all(text.as_bytes()).unwrap();
    LitByteStr::new(&encoder.finish().unwrap(), literal.span())
}

#[proc_macro]
pub fn packed_str(input: TokenStream) -> TokenStream {
    let literal = parse_macro_input!(input as LitStr);
    let text = literal.value();
    let data = compress(&literal, &text);
    let len = text.len();
    quote! {{
        static CACHE: ::std::sync::OnceLock<String> = ::std::sync::OnceLock::new();
        crate::compressed_assets::inflate_cached(&CACHE, #data, #len)
    }}
    .into()
}

struct Template {
    literal: LitStr,
    values: Vec<(Ident, Expr)>,
}

impl Parse for Template {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let literal = input.parse()?;
        let mut values = Vec::new();
        while !input.is_empty() {
            input.parse::<Token![,]>()?;
            if input.is_empty() {
                break;
            }
            let name: Ident = input.parse()?;
            input.parse::<Token![=]>()?;
            values.push((name, input.parse()?));
        }
        Ok(Self { literal, values })
    }
}

#[proc_macro]
pub fn packed_format(input: TokenStream) -> TokenStream {
    let Template {
        literal,
        mut values,
    } = parse_macro_input!(input as Template);
    let mut text = String::new();
    let mut slots = Vec::new();
    let mut used = vec![false; values.len()];
    let source = literal.value();
    let mut chars = source.chars().peekable();
    let error = |message: &str| -> TokenStream {
        syn::Error::new(literal.span(), message)
            .into_compile_error()
            .into()
    };
    while let Some(ch) = chars.next() {
        match ch {
            '{' | '}' if chars.next_if_eq(&ch).is_some() => text.push(ch),
            '{' => {
                let mut name = String::new();
                while let Some(c) = chars.next_if(|c| *c != '}') {
                    name.push(c);
                }
                if chars.next().is_none() {
                    return error("unterminated template argument");
                }
                let index = if let Some(index) = values.iter().position(|(key, _)| *key == name) {
                    index
                } else {
                    let Ok(mut key) = syn::parse_str::<Ident>(&name) else {
                        return error(&format!("expected a named display argument for {{{name}}}"));
                    };
                    key.set_span(literal.span());
                    values.push((key.clone(), syn::parse_quote!(#key)));
                    used.push(false);
                    values.len() - 1
                };
                used[index] = true;
                slots.push(index);
                text.push('\0');
            }
            '}' | '\0' => return error("unexpected delimiter in packed template"),
            _ => text.push(ch),
        }
    }
    if let Some(index) = used.iter().position(|value| !value) {
        return error(&format!("unused template argument {}", values[index].0));
    }
    let data = compress(&literal, &text);
    let args = values.iter().map(|(_, value)| value);
    let len = text.len();
    quote! {{
        static CACHE: ::std::sync::OnceLock<String> = ::std::sync::OnceLock::new();
        crate::compressed_assets::render(
            crate::compressed_assets::inflate_cached(&CACHE, #data, #len),
            &[#(#slots),*], &[#(&(#args)),*]
        )
    }}
    .into()
}

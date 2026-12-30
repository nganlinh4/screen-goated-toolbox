/// Encode directly into the document so neither the media nor the trailing
/// markup forces a second full-size buffer.
pub(crate) fn embed_media(mut header: String, bytes: &[u8], footer: &str) -> String {
    use base64::Engine;
    let encoded = base64::encoded_len(bytes.len(), true).expect("inline media length");
    header.reserve_exact(encoded + footer.len());
    base64::engine::general_purpose::STANDARD.encode_string(bytes, &mut header);
    header.push_str(footer);
    header
}

pub(crate) fn data_url(mime: &str, bytes: &[u8]) -> String {
    embed_media(format!("data:{mime};base64,"), bytes, "")
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine as _;

    #[test]
    fn binary_payloads_keep_their_padding_and_surrounding_text() {
        for len in 0..=66 {
            let payload = vec![len as u8; len];
            let encoded = base64::engine::general_purpose::STANDARD.encode(&payload);
            assert_eq!(
                data_url("image/png", &payload),
                format!("data:image/png;base64,{encoded}")
            );
            assert_eq!(
                embed_media("open".into(), &payload, "close"),
                format!("open{encoded}close")
            );
        }
    }
}

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use crate::error::{DiscordError, ValidationFault};

const MAX_FIELDS: usize = 25;
const MAX_TOTAL_TEXT: usize = 6000;
const MAX_TITLE_CHARS: usize = 256;
const MAX_DESCRIPTION_CHARS: usize = 4096;
const MAX_FOOTER_CHARS: usize = 2048;
const MAX_AUTHOR_NAME_CHARS: usize = 256;
const MAX_FIELD_NAME_CHARS: usize = 256;
const MAX_FIELD_VALUE_CHARS: usize = 1024;
const MAX_COLOR: u32 = 0x00FF_FFFF;
pub(crate) const MAX_CONTENT_CHARS: usize = 2000;
const IMAGE_URL_SCHEMES: [&str; 3] = ["http://", "https://", "attachment://"];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct DiscordEmbedField {
    pub(crate) name: String,
    pub(crate) value: String,
    pub(crate) inline: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct DiscordEmbed {
    pub(crate) title: Option<String>,
    pub(crate) description: Option<String>,
    pub(crate) color: Option<u32>,
    pub(crate) fields: Vec<DiscordEmbedField>,
    pub(crate) thumbnail_url: Option<String>,
    pub(crate) image_url: Option<String>,
    pub(crate) footer_text: Option<String>,
    pub(crate) author_name: Option<String>,
    pub(crate) timestamp: Option<OffsetDateTime>,
}

impl DiscordEmbed {
    pub(crate) fn validate(&self) -> Result<(), DiscordError> {
        if let Some(c) = self.color.filter(|&c| c > MAX_COLOR) {
            return Err(DiscordError::Validation(ValidationFault::ColorOutOfRange {
                color: c,
            }));
        }
        check_len("title", self.title.as_deref(), MAX_TITLE_CHARS)?;
        check_len(
            "description",
            self.description.as_deref(),
            MAX_DESCRIPTION_CHARS,
        )?;
        check_len("footer_text", self.footer_text.as_deref(), MAX_FOOTER_CHARS)?;
        check_len(
            "author_name",
            self.author_name.as_deref(),
            MAX_AUTHOR_NAME_CHARS,
        )?;
        check_image_url("thumbnail_url", self.thumbnail_url.as_deref())?;
        check_image_url("image_url", self.image_url.as_deref())?;
        if self.fields.len() > MAX_FIELDS {
            return Err(DiscordError::Validation(ValidationFault::TooManyFields {
                count: self.fields.len(),
                max: MAX_FIELDS,
            }));
        }
        for field in &self.fields {
            check_no_nul("field.name", &field.name)?;
            check_no_nul("field.value", &field.value)?;
            check_len("field.name", Some(&field.name), MAX_FIELD_NAME_CHARS)?;
            check_len("field.value", Some(&field.value), MAX_FIELD_VALUE_CHARS)?;
        }
        let total = self.total_text_len();
        if total > MAX_TOTAL_TEXT {
            return Err(DiscordError::Validation(ValidationFault::TotalTooLong {
                total,
                max: MAX_TOTAL_TEXT,
            }));
        }
        Ok(())
    }

    fn total_text_len(&self) -> usize {
        let mut n = 0usize;
        n += self
            .title
            .as_deref()
            .map(|s| s.chars().count())
            .unwrap_or(0);
        n += self
            .description
            .as_deref()
            .map(|s| s.chars().count())
            .unwrap_or(0);
        n += self
            .footer_text
            .as_deref()
            .map(|s| s.chars().count())
            .unwrap_or(0);
        n += self
            .author_name
            .as_deref()
            .map(|s| s.chars().count())
            .unwrap_or(0);
        for f in &self.fields {
            n += f.name.chars().count();
            n += f.value.chars().count();
        }
        n
    }
}

fn check_len(field: &'static str, value: Option<&str>, max: usize) -> Result<(), DiscordError> {
    let Some(s) = value else {
        return Ok(());
    };
    check_no_nul(field, s)?;
    let length = s.chars().count();
    if length > max {
        return Err(DiscordError::Validation(ValidationFault::PartTooLong {
            part: field,
            length,
            max,
        }));
    }
    Ok(())
}

fn check_image_url(field: &'static str, url: Option<&str>) -> Result<(), DiscordError> {
    let Some(url) = url else {
        return Ok(());
    };
    let lowered = url.trim_start().to_ascii_lowercase();
    if IMAGE_URL_SCHEMES
        .iter()
        .any(|scheme| lowered.starts_with(scheme))
    {
        Ok(())
    } else {
        Err(DiscordError::Validation(ValidationFault::ImageUrlScheme {
            part: field,
        }))
    }
}

fn check_no_nul(field: &'static str, s: &str) -> Result<(), DiscordError> {
    for c in s.chars() {
        if (c < '\x20' && c != '\n' && c != '\t') || c == '\x7f' {
            return Err(DiscordError::Validation(
                ValidationFault::ControlCharacter { part: field },
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    fn field_with_value(value: String) -> DiscordEmbedField {
        DiscordEmbedField {
            name: "n".to_owned(),
            value,
            inline: false,
        }
    }

    fn cyrillic_fields(fields: usize, chars_per_field: usize) -> Vec<DiscordEmbedField> {
        vec![
            DiscordEmbedField {
                name: String::new(),
                value: "я".repeat(chars_per_field),
                inline: false,
            };
            fields
        ]
    }

    fn embed_with_image(part: &str, url: &str) -> DiscordEmbed {
        match part {
            "thumbnail_url" => DiscordEmbed {
                thumbnail_url: Some(url.to_owned()),
                ..DiscordEmbed::default()
            },
            _ => DiscordEmbed {
                image_url: Some(url.to_owned()),
                ..DiscordEmbed::default()
            },
        }
    }

    mod validate {
        use super::*;

        #[rstest]
        #[case::empty_embed(DiscordEmbed::default())]
        #[case::newline_tab_in_description(DiscordEmbed {
            description: Some("line1\nline2\ttabbed".to_owned()),
            ..Default::default()
        })]
        fn accepts(#[case] embed: DiscordEmbed) {
            assert!(embed.validate().is_ok());
        }

        #[rstest]
        #[case::color_above_max(
            DiscordEmbed { color: Some(0x01_00_00_00), ..Default::default() },
            |f: &ValidationFault| matches!(f, ValidationFault::ColorOutOfRange { color: 0x01_00_00_00 })
        )]
        #[case::description_too_long(
            DiscordEmbed { description: Some("b".repeat(4097)), ..Default::default() },
            |f: &ValidationFault| matches!(f, ValidationFault::PartTooLong { part: "description", length: 4097, max: 4096 })
        )]
        #[case::too_many_fields(
            DiscordEmbed { fields: vec![field_with_value("v".to_owned()); 26], ..Default::default() },
            |f: &ValidationFault| matches!(f, ValidationFault::TooManyFields { count: 26, max: 25 })
        )]
        #[case::field_value_too_long(
            DiscordEmbed { fields: vec![field_with_value("x".repeat(1025))], ..Default::default() },
            |f: &ValidationFault| matches!(f, ValidationFault::PartTooLong { part: "field.value", length: 1025, max: 1024 })
        )]
        #[case::nul_in_title(
            DiscordEmbed { title: Some("bad\0char".to_owned()), ..Default::default() },
            |f: &ValidationFault| matches!(f, ValidationFault::ControlCharacter { part: "title" })
        )]
        #[case::control_char_in_description(
            DiscordEmbed { description: Some("bad\x01char".to_owned()), ..Default::default() },
            |f: &ValidationFault| matches!(f, ValidationFault::ControlCharacter { part: "description" })
        )]
        #[case::delete_char_in_field_value(
            DiscordEmbed { fields: vec![field_with_value("bad\x7fchar".to_owned())], ..Default::default() },
            |f: &ValidationFault| matches!(f, ValidationFault::ControlCharacter { part: "field.value" })
        )]
        fn rejects_with_fault(
            #[case] embed: DiscordEmbed,
            #[case] expected: fn(&ValidationFault) -> bool,
        ) {
            match embed.validate() {
                Err(DiscordError::Validation(fault)) => assert!(expected(&fault), "{fault:?}"),
                other => panic!("expected a validation fault, got {other:?}"),
            }
        }

        mod title_limit {
            use super::*;

            fn title_of(length: usize) -> DiscordEmbed {
                DiscordEmbed {
                    title: Some("я".repeat(length)),
                    ..Default::default()
                }
            }

            #[test]
            fn accepts_256_cyrillic_characters() {
                assert!(title_of(256).validate().is_ok());
            }

            #[test]
            fn rejects_257_cyrillic_characters() {
                assert!(matches!(
                    title_of(257).validate(),
                    Err(DiscordError::Validation(ValidationFault::PartTooLong {
                        part: "title",
                        length: 257,
                        max: 256,
                    }))
                ));
            }
        }

        mod total_text_limit {
            use super::*;

            fn at_limit() -> DiscordEmbed {
                DiscordEmbed {
                    fields: cyrillic_fields(12, 500),
                    ..Default::default()
                }
            }

            #[test]
            fn accepts_6000_cyrillic_characters() {
                assert!(at_limit().validate().is_ok());
            }

            #[test]
            fn rejects_6001_cyrillic_characters() {
                let over_limit = DiscordEmbed {
                    title: Some("я".to_owned()),
                    ..at_limit()
                };

                assert!(matches!(
                    over_limit.validate(),
                    Err(DiscordError::Validation(ValidationFault::TotalTooLong {
                        total: 6001,
                        max: 6000,
                    }))
                ));
            }
        }

        mod image_url {
            use super::*;

            #[rstest]
            #[case::https("https://cdn.example/a.png")]
            #[case::http("http://cdn.example/a.png")]
            #[case::upper_case_https("HTTPS://cdn.example/a.png")]
            #[case::attachment("attachment://a.png")]
            fn accepts_fetchable_scheme(
                #[case] url: &str,
                #[values("thumbnail_url", "image_url")] part: &str,
            ) {
                assert!(embed_with_image(part, url).validate().is_ok());
            }

            #[rstest]
            #[case::ftp("ftp://cdn.example/a.png")]
            #[case::file("file:///etc/passwd")]
            #[case::data("data:image/png;base64,AAAA")]
            #[case::javascript("javascript:alert(1)")]
            #[case::schemeless("cdn.example/a.png")]
            #[case::empty("")]
            fn rejects_unfetchable_scheme_naming_part(
                #[case] url: &str,
                #[values("thumbnail_url", "image_url")] part: &str,
            ) {
                assert!(matches!(
                    embed_with_image(part, url).validate(),
                    Err(DiscordError::Validation(ValidationFault::ImageUrlScheme { part: p })) if p == part
                ));
            }
        }
    }
}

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
    use super::*;

    #[test]
    fn valid_empty_embed_passes() {
        assert!(DiscordEmbed::default().validate().is_ok());
    }

    #[test]
    fn each_limit_or_forbidden_character_is_rejected() {
        let field = DiscordEmbedField {
            name: "n".to_owned(),
            value: "v".to_owned(),
            inline: false,
        };
        for (label, embed) in [
            (
                "color_above_max_rejected",
                DiscordEmbed {
                    color: Some(0x01_00_00_00),
                    ..Default::default()
                },
            ),
            (
                "title_too_long_rejected",
                DiscordEmbed {
                    title: Some("a".repeat(257)),
                    ..Default::default()
                },
            ),
            (
                "description_too_long_rejected",
                DiscordEmbed {
                    description: Some("b".repeat(4097)),
                    ..Default::default()
                },
            ),
            (
                "too_many_fields_rejected",
                DiscordEmbed {
                    fields: vec![field; 26],
                    ..Default::default()
                },
            ),
            (
                "null_byte_in_title_rejected",
                DiscordEmbed {
                    title: Some("bad\0char".to_owned()),
                    ..Default::default()
                },
            ),
            (
                "other_control_char_in_description_rejected",
                DiscordEmbed {
                    description: Some("bad\x01char".to_owned()),
                    ..Default::default()
                },
            ),
        ] {
            assert!(
                matches!(embed.validate(), Err(DiscordError::Validation(_))),
                "{label}"
            );
        }
    }

    #[test]
    fn newline_and_tab_are_allowed() {
        let e = DiscordEmbed {
            description: Some("line1\nline2\ttabbed".to_owned()),
            ..Default::default()
        };
        assert!(e.validate().is_ok());
    }

    #[test]
    fn total_text_over_6000_rejected() {
        let e = DiscordEmbed {
            title: Some("a".repeat(256)),
            description: Some("b".repeat(4096)),
            footer_text: Some("c".repeat(2048)),
            ..Default::default()
        };
        assert!(matches!(e.validate(), Err(DiscordError::Validation(_))));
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

    #[test]
    fn the_total_text_limit_counts_cyrillic_in_characters_not_bytes() {
        let at_limit = DiscordEmbed {
            fields: cyrillic_fields(12, 500),
            ..Default::default()
        };
        let over_limit = DiscordEmbed {
            title: Some("я".to_owned()),
            ..at_limit.clone()
        };

        assert!(at_limit.validate().is_ok(), "6000 characters must pass");
        assert!(matches!(
            over_limit.validate(),
            Err(DiscordError::Validation(ValidationFault::TotalTooLong {
                total: 6001,
                max: 6000,
            }))
        ));
    }

    #[test]
    fn a_title_is_measured_in_characters_not_bytes() {
        let title_of = |length: usize| DiscordEmbed {
            title: Some("я".repeat(length)),
            ..Default::default()
        };

        assert!(title_of(256).validate().is_ok());
        assert!(matches!(
            title_of(257).validate(),
            Err(DiscordError::Validation(ValidationFault::PartTooLong {
                part: "title",
                length: 257,
                max: 256,
            }))
        ));
    }

    #[test]
    fn embed_field_value_too_long_rejected() {
        let e = DiscordEmbed {
            fields: vec![DiscordEmbedField {
                name: "field".to_owned(),
                value: "x".repeat(1025),
                inline: false,
            }],
            ..Default::default()
        };
        assert!(matches!(e.validate(), Err(DiscordError::Validation(_))));
    }

    #[test]
    fn image_urls_must_use_a_scheme_discord_can_fetch() {
        for (url, accepted) in [
            ("https://cdn.example/a.png", true),
            ("http://cdn.example/a.png", true),
            ("HTTPS://cdn.example/a.png", true),
            ("attachment://a.png", true),
            ("ftp://cdn.example/a.png", false),
            ("file:///etc/passwd", false),
            ("data:image/png;base64,AAAA", false),
            ("javascript:alert(1)", false),
            ("cdn.example/a.png", false),
            ("", false),
        ] {
            let thumbnail = DiscordEmbed {
                thumbnail_url: Some(url.to_owned()),
                ..DiscordEmbed::default()
            };
            let image = DiscordEmbed {
                image_url: Some(url.to_owned()),
                ..DiscordEmbed::default()
            };
            for (embed, field) in [(thumbnail, "thumbnail_url"), (image, "image_url")] {
                match embed.validate() {
                    Ok(()) => assert!(accepted, "{field} must refuse {url:?}"),
                    Err(DiscordError::Validation(ValidationFault::ImageUrlScheme { part })) => {
                        assert!(!accepted, "{field} must accept {url:?}");
                        assert_eq!(part, field);
                    }
                    Err(other) => panic!("{field} {url:?} failed with {other:?}"),
                }
            }
        }
    }
}

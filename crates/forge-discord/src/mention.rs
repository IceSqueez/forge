use serde_json::{Value, json};

const PARSE_USERS: &str = "users";
const PARSE_ROLES: &str = "roles";
const PARSE_EVERYONE: &str = "everyone";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MentionPolicy {
    pub allow_users: bool,
    pub allow_roles: bool,
    pub allow_everyone: bool,
}

impl Default for MentionPolicy {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl MentionPolicy {
    pub(crate) const DEFAULT: Self = Self {
        allow_users: false,
        allow_roles: false,
        allow_everyone: false,
    };

    pub(crate) fn to_wire(self) -> Value {
        let mut parse = Vec::new();
        if self.allow_users {
            parse.push(PARSE_USERS);
        }
        if self.allow_roles {
            parse.push(PARSE_ROLES);
        }
        if self.allow_everyone {
            parse.push(PARSE_EVERYONE);
        }
        json!({ "parse": parse })
    }
}

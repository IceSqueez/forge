use forge_types::MessageCode;

use crate::messages::NAMESPACE;

const CATEGORY_TOKEN_SUPPORT: &str = "support";
const CATEGORY_TOKEN_CELEBRATION: &str = "celebration";
const CATEGORY_TOKEN_COMMUNITY: &str = "community";
const CATEGORY_TOKEN_STREAM: &str = "stream";
const CATEGORY_TOKEN_PLAY: &str = "play";
const CATEGORY_TOKEN_GOALS: &str = "goals";
const CATEGORY_TOKEN_NATURE: &str = "nature";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IconCategory {
    Support,
    Celebration,
    Community,
    Stream,
    Play,
    Goals,
    Nature,
}

impl IconCategory {
    pub const ALL: &'static [IconCategory] = &[
        Self::Support,
        Self::Celebration,
        Self::Community,
        Self::Stream,
        Self::Play,
        Self::Goals,
        Self::Nature,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Support => CATEGORY_TOKEN_SUPPORT,
            Self::Celebration => CATEGORY_TOKEN_CELEBRATION,
            Self::Community => CATEGORY_TOKEN_COMMUNITY,
            Self::Stream => CATEGORY_TOKEN_STREAM,
            Self::Play => CATEGORY_TOKEN_PLAY,
            Self::Goals => CATEGORY_TOKEN_GOALS,
            Self::Nature => CATEGORY_TOKEN_NATURE,
        }
    }
}

impl std::fmt::Display for IconCategory {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CuratedIcon {
    pub name: &'static str,
    label_code: &'static str,
    pub category: IconCategory,
    pub words: &'static [&'static str],
    source: &'static [u8],
}

impl CuratedIcon {
    pub fn bytes(&self) -> &'static [u8] {
        self.source
    }

    pub fn label(&self) -> String {
        humanize(self.name)
    }

    pub fn label_code(&self) -> MessageCode {
        MessageCode::from_static(NAMESPACE, self.label_code)
    }

    pub fn matches(&self, query: &str) -> bool {
        let needle = query.trim().to_ascii_lowercase();
        needle.is_empty()
            || self.name.contains(&needle)
            || self.label().to_ascii_lowercase().contains(&needle)
            || self.category.as_str().contains(&needle)
            || self.words.iter().any(|word| word.contains(&needle))
    }
}

fn humanize(name: &str) -> String {
    let spaced = name.replace('-', " ");
    let mut letters = spaced.chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => spaced,
    }
}

pub fn curated_icon(name: &str) -> Option<&'static CuratedIcon> {
    CURATED_ICONS.iter().find(|icon| icon.name == name)
}

pub const CURATED_ICONS: &[CuratedIcon] = &[
    CuratedIcon {
        name: "heart",
        label_code: "icon_heart",
        category: IconCategory::Support,
        words: &["love", "like"],
        source: include_bytes!("../../assets/icons/heart.svg"),
    },
    CuratedIcon {
        name: "heart-filled",
        label_code: "icon_heart_filled",
        category: IconCategory::Support,
        words: &["love", "like"],
        source: include_bytes!("../../assets/icons/heart-filled.svg"),
    },
    CuratedIcon {
        name: "heart-handshake",
        label_code: "icon_heart_handshake",
        category: IconCategory::Support,
        words: &["care", "charity"],
        source: include_bytes!("../../assets/icons/heart-handshake.svg"),
    },
    CuratedIcon {
        name: "hearts",
        label_code: "icon_hearts",
        category: IconCategory::Support,
        words: &["love"],
        source: include_bytes!("../../assets/icons/hearts.svg"),
    },
    CuratedIcon {
        name: "gift",
        label_code: "icon_gift",
        category: IconCategory::Support,
        words: &["present", "donation"],
        source: include_bytes!("../../assets/icons/gift.svg"),
    },
    CuratedIcon {
        name: "gift-card",
        label_code: "icon_gift_card",
        category: IconCategory::Support,
        words: &["present", "voucher"],
        source: include_bytes!("../../assets/icons/gift-card.svg"),
    },
    CuratedIcon {
        name: "crown",
        label_code: "icon_crown",
        category: IconCategory::Support,
        words: &["king", "queen", "royal", "vip"],
        source: include_bytes!("../../assets/icons/crown.svg"),
    },
    CuratedIcon {
        name: "diamond",
        label_code: "icon_diamond",
        category: IconCategory::Support,
        words: &["gem", "jewel"],
        source: include_bytes!("../../assets/icons/diamond.svg"),
    },
    CuratedIcon {
        name: "coin",
        label_code: "icon_coin",
        category: IconCategory::Support,
        words: &["money", "bits", "currency"],
        source: include_bytes!("../../assets/icons/coin.svg"),
    },
    CuratedIcon {
        name: "coins",
        label_code: "icon_coins",
        category: IconCategory::Support,
        words: &["money", "bits"],
        source: include_bytes!("../../assets/icons/coins.svg"),
    },
    CuratedIcon {
        name: "cash",
        label_code: "icon_cash",
        category: IconCategory::Support,
        words: &["money", "dollar"],
        source: include_bytes!("../../assets/icons/cash.svg"),
    },
    CuratedIcon {
        name: "moneybag",
        label_code: "icon_moneybag",
        category: IconCategory::Support,
        words: &["money", "donation", "tip"],
        source: include_bytes!("../../assets/icons/moneybag.svg"),
    },
    CuratedIcon {
        name: "pig-money",
        label_code: "icon_pig_money",
        category: IconCategory::Support,
        words: &["money", "savings"],
        source: include_bytes!("../../assets/icons/pig-money.svg"),
    },
    CuratedIcon {
        name: "receipt",
        label_code: "icon_receipt",
        category: IconCategory::Support,
        words: &["bill", "invoice"],
        source: include_bytes!("../../assets/icons/receipt.svg"),
    },
    CuratedIcon {
        name: "wallet",
        label_code: "icon_wallet",
        category: IconCategory::Support,
        words: &["money"],
        source: include_bytes!("../../assets/icons/wallet.svg"),
    },
    CuratedIcon {
        name: "award",
        label_code: "icon_award",
        category: IconCategory::Support,
        words: &["prize"],
        source: include_bytes!("../../assets/icons/award.svg"),
    },
    CuratedIcon {
        name: "medal",
        label_code: "icon_medal",
        category: IconCategory::Support,
        words: &["prize", "winner"],
        source: include_bytes!("../../assets/icons/medal.svg"),
    },
    CuratedIcon {
        name: "medal-2",
        label_code: "icon_medal_2",
        category: IconCategory::Support,
        words: &["prize", "winner"],
        source: include_bytes!("../../assets/icons/medal-2.svg"),
    },
    CuratedIcon {
        name: "trophy",
        label_code: "icon_trophy",
        category: IconCategory::Support,
        words: &["prize", "winner", "champion"],
        source: include_bytes!("../../assets/icons/trophy.svg"),
    },
    CuratedIcon {
        name: "rosette",
        label_code: "icon_rosette",
        category: IconCategory::Support,
        words: &["badge", "prize"],
        source: include_bytes!("../../assets/icons/rosette.svg"),
    },
    CuratedIcon {
        name: "certificate",
        label_code: "icon_certificate",
        category: IconCategory::Support,
        words: &["diploma", "award"],
        source: include_bytes!("../../assets/icons/certificate.svg"),
    },
    CuratedIcon {
        name: "ticket",
        label_code: "icon_ticket",
        category: IconCategory::Support,
        words: &["pass", "raffle"],
        source: include_bytes!("../../assets/icons/ticket.svg"),
    },
    CuratedIcon {
        name: "thumb-up",
        label_code: "icon_thumb_up",
        category: IconCategory::Support,
        words: &["like", "approve"],
        source: include_bytes!("../../assets/icons/thumb-up.svg"),
    },
    CuratedIcon {
        name: "star",
        label_code: "icon_star",
        category: IconCategory::Support,
        words: &["favorite"],
        source: include_bytes!("../../assets/icons/star.svg"),
    },
    CuratedIcon {
        name: "star-filled",
        label_code: "icon_star_filled",
        category: IconCategory::Support,
        words: &["favorite"],
        source: include_bytes!("../../assets/icons/star-filled.svg"),
    },
    CuratedIcon {
        name: "stars",
        label_code: "icon_stars",
        category: IconCategory::Support,
        words: &["favorite"],
        source: include_bytes!("../../assets/icons/stars.svg"),
    },
    CuratedIcon {
        name: "sparkles",
        label_code: "icon_sparkles",
        category: IconCategory::Support,
        words: &["shine", "magic"],
        source: include_bytes!("../../assets/icons/sparkles.svg"),
    },
    CuratedIcon {
        name: "confetti",
        label_code: "icon_confetti",
        category: IconCategory::Celebration,
        words: &["party", "celebrate"],
        source: include_bytes!("../../assets/icons/confetti.svg"),
    },
    CuratedIcon {
        name: "balloon",
        label_code: "icon_balloon",
        category: IconCategory::Celebration,
        words: &["party"],
        source: include_bytes!("../../assets/icons/balloon.svg"),
    },
    CuratedIcon {
        name: "cake",
        label_code: "icon_cake",
        category: IconCategory::Celebration,
        words: &["birthday"],
        source: include_bytes!("../../assets/icons/cake.svg"),
    },
    CuratedIcon {
        name: "candle",
        label_code: "icon_candle",
        category: IconCategory::Celebration,
        words: &["birthday"],
        source: include_bytes!("../../assets/icons/candle.svg"),
    },
    CuratedIcon {
        name: "glass-champagne",
        label_code: "icon_glass_champagne",
        category: IconCategory::Celebration,
        words: &["drink", "toast", "party"],
        source: include_bytes!("../../assets/icons/glass-champagne.svg"),
    },
    CuratedIcon {
        name: "glass-cocktail",
        label_code: "icon_glass_cocktail",
        category: IconCategory::Celebration,
        words: &["drink", "party"],
        source: include_bytes!("../../assets/icons/glass-cocktail.svg"),
    },
    CuratedIcon {
        name: "laurel-wreath",
        label_code: "icon_laurel_wreath",
        category: IconCategory::Celebration,
        words: &["victory", "winner"],
        source: include_bytes!("../../assets/icons/laurel-wreath.svg"),
    },
    CuratedIcon {
        name: "comet",
        label_code: "icon_comet",
        category: IconCategory::Celebration,
        words: &["space"],
        source: include_bytes!("../../assets/icons/comet.svg"),
    },
    CuratedIcon {
        name: "rainbow",
        label_code: "icon_rainbow",
        category: IconCategory::Celebration,
        words: &["pride", "colors"],
        source: include_bytes!("../../assets/icons/rainbow.svg"),
    },
    CuratedIcon {
        name: "candy",
        label_code: "icon_candy",
        category: IconCategory::Celebration,
        words: &["sweet"],
        source: include_bytes!("../../assets/icons/candy.svg"),
    },
    CuratedIcon {
        name: "lollipop",
        label_code: "icon_lollipop",
        category: IconCategory::Celebration,
        words: &["sweet", "candy"],
        source: include_bytes!("../../assets/icons/lollipop.svg"),
    },
    CuratedIcon {
        name: "mood-happy",
        label_code: "icon_mood_happy",
        category: IconCategory::Celebration,
        words: &["face", "emoji", "smile"],
        source: include_bytes!("../../assets/icons/mood-happy.svg"),
    },
    CuratedIcon {
        name: "mood-smile",
        label_code: "icon_mood_smile",
        category: IconCategory::Celebration,
        words: &["face", "emoji", "smile"],
        source: include_bytes!("../../assets/icons/mood-smile.svg"),
    },
    CuratedIcon {
        name: "mood-crazy-happy",
        label_code: "icon_mood_crazy_happy",
        category: IconCategory::Celebration,
        words: &["face", "emoji", "excited"],
        source: include_bytes!("../../assets/icons/mood-crazy-happy.svg"),
    },
    CuratedIcon {
        name: "mood-tongue",
        label_code: "icon_mood_tongue",
        category: IconCategory::Celebration,
        words: &["face", "emoji"],
        source: include_bytes!("../../assets/icons/mood-tongue.svg"),
    },
    CuratedIcon {
        name: "mood-heart",
        label_code: "icon_mood_heart",
        category: IconCategory::Celebration,
        words: &["face", "emoji", "love"],
        source: include_bytes!("../../assets/icons/mood-heart.svg"),
    },
    CuratedIcon {
        name: "mood-wink",
        label_code: "icon_mood_wink",
        category: IconCategory::Celebration,
        words: &["face", "emoji"],
        source: include_bytes!("../../assets/icons/mood-wink.svg"),
    },
    CuratedIcon {
        name: "mood-cry",
        label_code: "icon_mood_cry",
        category: IconCategory::Celebration,
        words: &["face", "emoji", "sad"],
        source: include_bytes!("../../assets/icons/mood-cry.svg"),
    },
    CuratedIcon {
        name: "mood-surprised",
        label_code: "icon_mood_surprised",
        category: IconCategory::Celebration,
        words: &["face", "emoji", "shock"],
        source: include_bytes!("../../assets/icons/mood-surprised.svg"),
    },
    CuratedIcon {
        name: "mood-nerd",
        label_code: "icon_mood_nerd",
        category: IconCategory::Celebration,
        words: &["face", "emoji", "glasses"],
        source: include_bytes!("../../assets/icons/mood-nerd.svg"),
    },
    CuratedIcon {
        name: "mood-kid",
        label_code: "icon_mood_kid",
        category: IconCategory::Celebration,
        words: &["face", "emoji"],
        source: include_bytes!("../../assets/icons/mood-kid.svg"),
    },
    CuratedIcon {
        name: "user",
        label_code: "icon_user",
        category: IconCategory::Community,
        words: &["person", "viewer"],
        source: include_bytes!("../../assets/icons/user.svg"),
    },
    CuratedIcon {
        name: "user-plus",
        label_code: "icon_user_plus",
        category: IconCategory::Community,
        words: &["follow", "join", "new"],
        source: include_bytes!("../../assets/icons/user-plus.svg"),
    },
    CuratedIcon {
        name: "user-check",
        label_code: "icon_user_check",
        category: IconCategory::Community,
        words: &["follow", "verified"],
        source: include_bytes!("../../assets/icons/user-check.svg"),
    },
    CuratedIcon {
        name: "user-heart",
        label_code: "icon_user_heart",
        category: IconCategory::Community,
        words: &["follower", "fan"],
        source: include_bytes!("../../assets/icons/user-heart.svg"),
    },
    CuratedIcon {
        name: "user-star",
        label_code: "icon_user_star",
        category: IconCategory::Community,
        words: &["follower", "vip"],
        source: include_bytes!("../../assets/icons/user-star.svg"),
    },
    CuratedIcon {
        name: "users",
        label_code: "icon_users",
        category: IconCategory::Community,
        words: &["viewers", "people"],
        source: include_bytes!("../../assets/icons/users.svg"),
    },
    CuratedIcon {
        name: "users-group",
        label_code: "icon_users_group",
        category: IconCategory::Community,
        words: &["community", "viewers"],
        source: include_bytes!("../../assets/icons/users-group.svg"),
    },
    CuratedIcon {
        name: "friends",
        label_code: "icon_friends",
        category: IconCategory::Community,
        words: &["community", "people"],
        source: include_bytes!("../../assets/icons/friends.svg"),
    },
    CuratedIcon {
        name: "message",
        label_code: "icon_message",
        category: IconCategory::Community,
        words: &["chat"],
        source: include_bytes!("../../assets/icons/message.svg"),
    },
    CuratedIcon {
        name: "message-circle",
        label_code: "icon_message_circle",
        category: IconCategory::Community,
        words: &["chat"],
        source: include_bytes!("../../assets/icons/message-circle.svg"),
    },
    CuratedIcon {
        name: "message-2",
        label_code: "icon_message_2",
        category: IconCategory::Community,
        words: &["chat"],
        source: include_bytes!("../../assets/icons/message-2.svg"),
    },
    CuratedIcon {
        name: "messages",
        label_code: "icon_messages",
        category: IconCategory::Community,
        words: &["chat"],
        source: include_bytes!("../../assets/icons/messages.svg"),
    },
    CuratedIcon {
        name: "message-heart",
        label_code: "icon_message_heart",
        category: IconCategory::Community,
        words: &["chat", "love"],
        source: include_bytes!("../../assets/icons/message-heart.svg"),
    },
    CuratedIcon {
        name: "message-star",
        label_code: "icon_message_star",
        category: IconCategory::Community,
        words: &["chat", "highlight"],
        source: include_bytes!("../../assets/icons/message-star.svg"),
    },
    CuratedIcon {
        name: "speakerphone",
        label_code: "icon_speakerphone",
        category: IconCategory::Community,
        words: &["announce", "shout"],
        source: include_bytes!("../../assets/icons/speakerphone.svg"),
    },
    CuratedIcon {
        name: "bell",
        label_code: "icon_bell",
        category: IconCategory::Community,
        words: &["notify", "alert"],
        source: include_bytes!("../../assets/icons/bell.svg"),
    },
    CuratedIcon {
        name: "bell-ringing",
        label_code: "icon_bell_ringing",
        category: IconCategory::Community,
        words: &["notify", "alert"],
        source: include_bytes!("../../assets/icons/bell-ringing.svg"),
    },
    CuratedIcon {
        name: "bell-heart",
        label_code: "icon_bell_heart",
        category: IconCategory::Community,
        words: &["notify", "follow"],
        source: include_bytes!("../../assets/icons/bell-heart.svg"),
    },
    CuratedIcon {
        name: "at",
        label_code: "icon_at",
        category: IconCategory::Community,
        words: &["mention"],
        source: include_bytes!("../../assets/icons/at.svg"),
    },
    CuratedIcon {
        name: "hash",
        label_code: "icon_hash",
        category: IconCategory::Community,
        words: &["tag", "channel"],
        source: include_bytes!("../../assets/icons/hash.svg"),
    },
    CuratedIcon {
        name: "eye",
        label_code: "icon_eye",
        category: IconCategory::Community,
        words: &["watch", "viewers"],
        source: include_bytes!("../../assets/icons/eye.svg"),
    },
    CuratedIcon {
        name: "flag",
        label_code: "icon_flag",
        category: IconCategory::Community,
        words: &["report", "mark"],
        source: include_bytes!("../../assets/icons/flag.svg"),
    },
    CuratedIcon {
        name: "pin",
        label_code: "icon_pin",
        category: IconCategory::Community,
        words: &["mark"],
        source: include_bytes!("../../assets/icons/pin.svg"),
    },
    CuratedIcon {
        name: "bookmark",
        label_code: "icon_bookmark",
        category: IconCategory::Community,
        words: &["save"],
        source: include_bytes!("../../assets/icons/bookmark.svg"),
    },
    CuratedIcon {
        name: "broadcast",
        label_code: "icon_broadcast",
        category: IconCategory::Stream,
        words: &["live", "stream"],
        source: include_bytes!("../../assets/icons/broadcast.svg"),
    },
    CuratedIcon {
        name: "antenna",
        label_code: "icon_antenna",
        category: IconCategory::Stream,
        words: &["signal", "live"],
        source: include_bytes!("../../assets/icons/antenna.svg"),
    },
    CuratedIcon {
        name: "video",
        label_code: "icon_video",
        category: IconCategory::Stream,
        words: &["camera", "stream"],
        source: include_bytes!("../../assets/icons/video.svg"),
    },
    CuratedIcon {
        name: "camera",
        label_code: "icon_camera",
        category: IconCategory::Stream,
        words: &["photo"],
        source: include_bytes!("../../assets/icons/camera.svg"),
    },
    CuratedIcon {
        name: "microphone",
        label_code: "icon_microphone",
        category: IconCategory::Stream,
        words: &["mic", "audio"],
        source: include_bytes!("../../assets/icons/microphone.svg"),
    },
    CuratedIcon {
        name: "microphone-2",
        label_code: "icon_microphone_2",
        category: IconCategory::Stream,
        words: &["mic", "audio"],
        source: include_bytes!("../../assets/icons/microphone-2.svg"),
    },
    CuratedIcon {
        name: "headphones",
        label_code: "icon_headphones",
        category: IconCategory::Stream,
        words: &["audio"],
        source: include_bytes!("../../assets/icons/headphones.svg"),
    },
    CuratedIcon {
        name: "headset",
        label_code: "icon_headset",
        category: IconCategory::Stream,
        words: &["audio", "chat"],
        source: include_bytes!("../../assets/icons/headset.svg"),
    },
    CuratedIcon {
        name: "music",
        label_code: "icon_music",
        category: IconCategory::Stream,
        words: &["song", "audio"],
        source: include_bytes!("../../assets/icons/music.svg"),
    },
    CuratedIcon {
        name: "playlist",
        label_code: "icon_playlist",
        category: IconCategory::Stream,
        words: &["music", "queue"],
        source: include_bytes!("../../assets/icons/playlist.svg"),
    },
    CuratedIcon {
        name: "vinyl",
        label_code: "icon_vinyl",
        category: IconCategory::Stream,
        words: &["music", "record"],
        source: include_bytes!("../../assets/icons/vinyl.svg"),
    },
    CuratedIcon {
        name: "radio",
        label_code: "icon_radio",
        category: IconCategory::Stream,
        words: &["audio"],
        source: include_bytes!("../../assets/icons/radio.svg"),
    },
    CuratedIcon {
        name: "device-tv",
        label_code: "icon_device_tv",
        category: IconCategory::Stream,
        words: &["screen"],
        source: include_bytes!("../../assets/icons/device-tv.svg"),
    },
    CuratedIcon {
        name: "device-gamepad-2",
        label_code: "icon_device_gamepad_2",
        category: IconCategory::Stream,
        words: &["game", "controller"],
        source: include_bytes!("../../assets/icons/device-gamepad-2.svg"),
    },
    CuratedIcon {
        name: "device-gamepad",
        label_code: "icon_device_gamepad",
        category: IconCategory::Stream,
        words: &["game", "controller"],
        source: include_bytes!("../../assets/icons/device-gamepad.svg"),
    },
    CuratedIcon {
        name: "movie",
        label_code: "icon_movie",
        category: IconCategory::Stream,
        words: &["film", "video"],
        source: include_bytes!("../../assets/icons/movie.svg"),
    },
    CuratedIcon {
        name: "photo",
        label_code: "icon_photo",
        category: IconCategory::Stream,
        words: &["image", "picture"],
        source: include_bytes!("../../assets/icons/photo.svg"),
    },
    CuratedIcon {
        name: "player-play",
        label_code: "icon_player_play",
        category: IconCategory::Stream,
        words: &["start"],
        source: include_bytes!("../../assets/icons/player-play.svg"),
    },
    CuratedIcon {
        name: "player-pause",
        label_code: "icon_player_pause",
        category: IconCategory::Stream,
        words: &["stop"],
        source: include_bytes!("../../assets/icons/player-pause.svg"),
    },
    CuratedIcon {
        name: "player-record",
        label_code: "icon_player_record",
        category: IconCategory::Stream,
        words: &["rec"],
        source: include_bytes!("../../assets/icons/player-record.svg"),
    },
    CuratedIcon {
        name: "volume",
        label_code: "icon_volume",
        category: IconCategory::Stream,
        words: &["sound", "audio"],
        source: include_bytes!("../../assets/icons/volume.svg"),
    },
    CuratedIcon {
        name: "screen-share",
        label_code: "icon_screen_share",
        category: IconCategory::Stream,
        words: &["stream", "display"],
        source: include_bytes!("../../assets/icons/screen-share.svg"),
    },
    CuratedIcon {
        name: "sword",
        label_code: "icon_sword",
        category: IconCategory::Play,
        words: &["fight", "battle"],
        source: include_bytes!("../../assets/icons/sword.svg"),
    },
    CuratedIcon {
        name: "swords",
        label_code: "icon_swords",
        category: IconCategory::Play,
        words: &["fight", "battle", "pvp"],
        source: include_bytes!("../../assets/icons/swords.svg"),
    },
    CuratedIcon {
        name: "shield",
        label_code: "icon_shield",
        category: IconCategory::Play,
        words: &["defense", "protect"],
        source: include_bytes!("../../assets/icons/shield.svg"),
    },
    CuratedIcon {
        name: "shield-star",
        label_code: "icon_shield_star",
        category: IconCategory::Play,
        words: &["defense", "mod"],
        source: include_bytes!("../../assets/icons/shield-star.svg"),
    },
    CuratedIcon {
        name: "target",
        label_code: "icon_target",
        category: IconCategory::Play,
        words: &["aim", "goal"],
        source: include_bytes!("../../assets/icons/target.svg"),
    },
    CuratedIcon {
        name: "target-arrow",
        label_code: "icon_target_arrow",
        category: IconCategory::Play,
        words: &["aim", "goal"],
        source: include_bytes!("../../assets/icons/target-arrow.svg"),
    },
    CuratedIcon {
        name: "dice",
        label_code: "icon_dice",
        category: IconCategory::Play,
        words: &["random", "luck"],
        source: include_bytes!("../../assets/icons/dice.svg"),
    },
    CuratedIcon {
        name: "dice-5",
        label_code: "icon_dice_5",
        category: IconCategory::Play,
        words: &["random", "luck"],
        source: include_bytes!("../../assets/icons/dice-5.svg"),
    },
    CuratedIcon {
        name: "puzzle",
        label_code: "icon_puzzle",
        category: IconCategory::Play,
        words: &["game"],
        source: include_bytes!("../../assets/icons/puzzle.svg"),
    },
    CuratedIcon {
        name: "chess",
        label_code: "icon_chess",
        category: IconCategory::Play,
        words: &["game", "strategy"],
        source: include_bytes!("../../assets/icons/chess.svg"),
    },
    CuratedIcon {
        name: "chess-knight",
        label_code: "icon_chess_knight",
        category: IconCategory::Play,
        words: &["game", "strategy"],
        source: include_bytes!("../../assets/icons/chess-knight.svg"),
    },
    CuratedIcon {
        name: "cards",
        label_code: "icon_cards",
        category: IconCategory::Play,
        words: &["game", "poker"],
        source: include_bytes!("../../assets/icons/cards.svg"),
    },
    CuratedIcon {
        name: "ghost",
        label_code: "icon_ghost",
        category: IconCategory::Play,
        words: &["spooky", "halloween"],
        source: include_bytes!("../../assets/icons/ghost.svg"),
    },
    CuratedIcon {
        name: "skull",
        label_code: "icon_skull",
        category: IconCategory::Play,
        words: &["death", "spooky"],
        source: include_bytes!("../../assets/icons/skull.svg"),
    },
    CuratedIcon {
        name: "alien",
        label_code: "icon_alien",
        category: IconCategory::Play,
        words: &["space", "ufo"],
        source: include_bytes!("../../assets/icons/alien.svg"),
    },
    CuratedIcon {
        name: "robot",
        label_code: "icon_robot",
        category: IconCategory::Play,
        words: &["bot"],
        source: include_bytes!("../../assets/icons/robot.svg"),
    },
    CuratedIcon {
        name: "wand",
        label_code: "icon_wand",
        category: IconCategory::Play,
        words: &["magic"],
        source: include_bytes!("../../assets/icons/wand.svg"),
    },
    CuratedIcon {
        name: "crystal-ball",
        label_code: "icon_crystal_ball",
        category: IconCategory::Play,
        words: &["magic", "fortune"],
        source: include_bytes!("../../assets/icons/crystal-ball.svg"),
    },
    CuratedIcon {
        name: "flask",
        label_code: "icon_flask",
        category: IconCategory::Play,
        words: &["potion", "science"],
        source: include_bytes!("../../assets/icons/flask.svg"),
    },
    CuratedIcon {
        name: "poo",
        label_code: "icon_poo",
        category: IconCategory::Play,
        words: &["poop"],
        source: include_bytes!("../../assets/icons/poo.svg"),
    },
    CuratedIcon {
        name: "ufo",
        label_code: "icon_ufo",
        category: IconCategory::Play,
        words: &["alien", "space"],
        source: include_bytes!("../../assets/icons/ufo.svg"),
    },
    CuratedIcon {
        name: "planet",
        label_code: "icon_planet",
        category: IconCategory::Play,
        words: &["space"],
        source: include_bytes!("../../assets/icons/planet.svg"),
    },
    CuratedIcon {
        name: "meteor",
        label_code: "icon_meteor",
        category: IconCategory::Play,
        words: &["space"],
        source: include_bytes!("../../assets/icons/meteor.svg"),
    },
    CuratedIcon {
        name: "bomb",
        label_code: "icon_bomb",
        category: IconCategory::Play,
        words: &["explode"],
        source: include_bytes!("../../assets/icons/bomb.svg"),
    },
    CuratedIcon {
        name: "flame",
        label_code: "icon_flame",
        category: IconCategory::Play,
        words: &["fire", "hot"],
        source: include_bytes!("../../assets/icons/flame.svg"),
    },
    CuratedIcon {
        name: "bolt",
        label_code: "icon_bolt",
        category: IconCategory::Play,
        words: &["lightning", "power"],
        source: include_bytes!("../../assets/icons/bolt.svg"),
    },
    CuratedIcon {
        name: "rocket",
        label_code: "icon_rocket",
        category: IconCategory::Play,
        words: &["launch", "boost"],
        source: include_bytes!("../../assets/icons/rocket.svg"),
    },
    CuratedIcon {
        name: "flag-3",
        label_code: "icon_flag_3",
        category: IconCategory::Goals,
        words: &["goal", "finish"],
        source: include_bytes!("../../assets/icons/flag-3.svg"),
    },
    CuratedIcon {
        name: "chart-bar",
        label_code: "icon_chart_bar",
        category: IconCategory::Goals,
        words: &["stats", "graph"],
        source: include_bytes!("../../assets/icons/chart-bar.svg"),
    },
    CuratedIcon {
        name: "chart-line",
        label_code: "icon_chart_line",
        category: IconCategory::Goals,
        words: &["stats", "graph", "trend"],
        source: include_bytes!("../../assets/icons/chart-line.svg"),
    },
    CuratedIcon {
        name: "trending-up",
        label_code: "icon_trending_up",
        category: IconCategory::Goals,
        words: &["growth", "stats"],
        source: include_bytes!("../../assets/icons/trending-up.svg"),
    },
    CuratedIcon {
        name: "progress",
        label_code: "icon_progress",
        category: IconCategory::Goals,
        words: &["bar", "loading"],
        source: include_bytes!("../../assets/icons/progress.svg"),
    },
    CuratedIcon {
        name: "hourglass",
        label_code: "icon_hourglass",
        category: IconCategory::Goals,
        words: &["time", "wait"],
        source: include_bytes!("../../assets/icons/hourglass.svg"),
    },
    CuratedIcon {
        name: "clock",
        label_code: "icon_clock",
        category: IconCategory::Goals,
        words: &["time"],
        source: include_bytes!("../../assets/icons/clock.svg"),
    },
    CuratedIcon {
        name: "alarm",
        label_code: "icon_alarm",
        category: IconCategory::Goals,
        words: &["time", "reminder"],
        source: include_bytes!("../../assets/icons/alarm.svg"),
    },
    CuratedIcon {
        name: "stopwatch",
        label_code: "icon_stopwatch",
        category: IconCategory::Goals,
        words: &["timer", "speedrun"],
        source: include_bytes!("../../assets/icons/stopwatch.svg"),
    },
    CuratedIcon {
        name: "calendar",
        label_code: "icon_calendar",
        category: IconCategory::Goals,
        words: &["date", "schedule"],
        source: include_bytes!("../../assets/icons/calendar.svg"),
    },
    CuratedIcon {
        name: "calendar-event",
        label_code: "icon_calendar_event",
        category: IconCategory::Goals,
        words: &["date", "schedule"],
        source: include_bytes!("../../assets/icons/calendar-event.svg"),
    },
    CuratedIcon {
        name: "checklist",
        label_code: "icon_checklist",
        category: IconCategory::Goals,
        words: &["tasks", "todo"],
        source: include_bytes!("../../assets/icons/checklist.svg"),
    },
    CuratedIcon {
        name: "circle-check",
        label_code: "icon_circle_check",
        category: IconCategory::Goals,
        words: &["done", "ok"],
        source: include_bytes!("../../assets/icons/circle-check.svg"),
    },
    CuratedIcon {
        name: "circle-x",
        label_code: "icon_circle_x",
        category: IconCategory::Goals,
        words: &["fail", "error"],
        source: include_bytes!("../../assets/icons/circle-x.svg"),
    },
    CuratedIcon {
        name: "check",
        label_code: "icon_check",
        category: IconCategory::Goals,
        words: &["done", "ok"],
        source: include_bytes!("../../assets/icons/check.svg"),
    },
    CuratedIcon {
        name: "x",
        label_code: "icon_x",
        category: IconCategory::Goals,
        words: &["close", "fail"],
        source: include_bytes!("../../assets/icons/x.svg"),
    },
    CuratedIcon {
        name: "plus",
        label_code: "icon_plus",
        category: IconCategory::Goals,
        words: &["add", "new"],
        source: include_bytes!("../../assets/icons/plus.svg"),
    },
    CuratedIcon {
        name: "info-circle",
        label_code: "icon_info_circle",
        category: IconCategory::Goals,
        words: &["help", "about"],
        source: include_bytes!("../../assets/icons/info-circle.svg"),
    },
    CuratedIcon {
        name: "alert-triangle",
        label_code: "icon_alert_triangle",
        category: IconCategory::Goals,
        words: &["warning", "caution"],
        source: include_bytes!("../../assets/icons/alert-triangle.svg"),
    },
    CuratedIcon {
        name: "lock",
        label_code: "icon_lock",
        category: IconCategory::Goals,
        words: &["private", "secure"],
        source: include_bytes!("../../assets/icons/lock.svg"),
    },
    CuratedIcon {
        name: "key",
        label_code: "icon_key",
        category: IconCategory::Goals,
        words: &["unlock", "access"],
        source: include_bytes!("../../assets/icons/key.svg"),
    },
    CuratedIcon {
        name: "sun",
        label_code: "icon_sun",
        category: IconCategory::Nature,
        words: &["day", "light"],
        source: include_bytes!("../../assets/icons/sun.svg"),
    },
    CuratedIcon {
        name: "moon",
        label_code: "icon_moon",
        category: IconCategory::Nature,
        words: &["night", "dark"],
        source: include_bytes!("../../assets/icons/moon.svg"),
    },
    CuratedIcon {
        name: "cloud",
        label_code: "icon_cloud",
        category: IconCategory::Nature,
        words: &["weather"],
        source: include_bytes!("../../assets/icons/cloud.svg"),
    },
    CuratedIcon {
        name: "snowflake",
        label_code: "icon_snowflake",
        category: IconCategory::Nature,
        words: &["winter", "cold"],
        source: include_bytes!("../../assets/icons/snowflake.svg"),
    },
    CuratedIcon {
        name: "leaf",
        label_code: "icon_leaf",
        category: IconCategory::Nature,
        words: &["nature", "plant"],
        source: include_bytes!("../../assets/icons/leaf.svg"),
    },
    CuratedIcon {
        name: "flower",
        label_code: "icon_flower",
        category: IconCategory::Nature,
        words: &["plant"],
        source: include_bytes!("../../assets/icons/flower.svg"),
    },
    CuratedIcon {
        name: "clover",
        label_code: "icon_clover",
        category: IconCategory::Nature,
        words: &["luck"],
        source: include_bytes!("../../assets/icons/clover.svg"),
    },
    CuratedIcon {
        name: "paw",
        label_code: "icon_paw",
        category: IconCategory::Nature,
        words: &["pet", "animal"],
        source: include_bytes!("../../assets/icons/paw.svg"),
    },
    CuratedIcon {
        name: "cat",
        label_code: "icon_cat",
        category: IconCategory::Nature,
        words: &["pet", "animal"],
        source: include_bytes!("../../assets/icons/cat.svg"),
    },
    CuratedIcon {
        name: "dog",
        label_code: "icon_dog",
        category: IconCategory::Nature,
        words: &["pet", "animal"],
        source: include_bytes!("../../assets/icons/dog.svg"),
    },
    CuratedIcon {
        name: "fish",
        label_code: "icon_fish",
        category: IconCategory::Nature,
        words: &["animal"],
        source: include_bytes!("../../assets/icons/fish.svg"),
    },
    CuratedIcon {
        name: "butterfly",
        label_code: "icon_butterfly",
        category: IconCategory::Nature,
        words: &["animal"],
        source: include_bytes!("../../assets/icons/butterfly.svg"),
    },
    CuratedIcon {
        name: "feather",
        label_code: "icon_feather",
        category: IconCategory::Nature,
        words: &["bird", "light"],
        source: include_bytes!("../../assets/icons/feather.svg"),
    },
    CuratedIcon {
        name: "coffee",
        label_code: "icon_coffee",
        category: IconCategory::Nature,
        words: &["drink"],
        source: include_bytes!("../../assets/icons/coffee.svg"),
    },
    CuratedIcon {
        name: "pizza",
        label_code: "icon_pizza",
        category: IconCategory::Nature,
        words: &["food"],
        source: include_bytes!("../../assets/icons/pizza.svg"),
    },
    CuratedIcon {
        name: "cookie",
        label_code: "icon_cookie",
        category: IconCategory::Nature,
        words: &["food", "sweet"],
        source: include_bytes!("../../assets/icons/cookie.svg"),
    },
    CuratedIcon {
        name: "beer",
        label_code: "icon_beer",
        category: IconCategory::Nature,
        words: &["drink"],
        source: include_bytes!("../../assets/icons/beer.svg"),
    },
    CuratedIcon {
        name: "ice-cream",
        label_code: "icon_ice_cream",
        category: IconCategory::Nature,
        words: &["food", "sweet"],
        source: include_bytes!("../../assets/icons/ice-cream.svg"),
    },
    CuratedIcon {
        name: "apple",
        label_code: "icon_apple",
        category: IconCategory::Nature,
        words: &["fruit", "food"],
        source: include_bytes!("../../assets/icons/apple.svg"),
    },
    CuratedIcon {
        name: "world",
        label_code: "icon_world",
        category: IconCategory::Nature,
        words: &["globe", "earth"],
        source: include_bytes!("../../assets/icons/world.svg"),
    },
    CuratedIcon {
        name: "globe",
        label_code: "icon_globe",
        category: IconCategory::Nature,
        words: &["world", "earth"],
        source: include_bytes!("../../assets/icons/globe.svg"),
    },
    CuratedIcon {
        name: "home",
        label_code: "icon_home",
        category: IconCategory::Nature,
        words: &["house"],
        source: include_bytes!("../../assets/icons/home.svg"),
    },
    CuratedIcon {
        name: "map-pin",
        label_code: "icon_map_pin",
        category: IconCategory::Nature,
        words: &["location"],
        source: include_bytes!("../../assets/icons/map-pin.svg"),
    },
    CuratedIcon {
        name: "compass",
        label_code: "icon_compass",
        category: IconCategory::Nature,
        words: &["direction"],
        source: include_bytes!("../../assets/icons/compass.svg"),
    },
];

#[cfg(test)]
mod tests {
    mod humanize {
        use rstest::rstest;

        use super::super::humanize;

        #[rstest]
        #[case::single_word("heart", "Heart")]
        #[case::hyphenated("star-filled", "Star filled")]
        #[case::trailing_number("device-gamepad-2", "Device gamepad 2")]
        #[case::already_capitalized("Compass", "Compass")]
        #[case::empty("", "")]
        fn spends_hyphens_as_spaces_and_capitalizes(#[case] name: &str, #[case] expected: &str) {
            assert_eq!(humanize(name), expected);
        }
    }
}

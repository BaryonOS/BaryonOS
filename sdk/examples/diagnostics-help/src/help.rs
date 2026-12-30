//! Offline help, compiled into the app: no network, file or service access is
//! needed to read it. The words are in the shared text catalogue; the app wraps
//! each paragraph to the width of its window.
use nieuw_os_graphics::text::labels::Labels;

/// One text, in the language of the given table.
pub type Text = fn(&'static Labels) -> &'static str;

pub struct Topic {
    pub title: Text,
    /// A paragraph, list item or empty line each.
    pub lines: &'static [Text],
}

const BLANK: Text = |_| "";

pub static TOPICS: [Topic; 5] = [
    Topic {
        title: |l| l.help_welcome(),
        lines: &[
            |l| l.help_welcome_about(),
            |l| l.help_welcome_offline(),
            BLANK,
            |l| l.help_welcome_choose(),
        ],
    },
    Topic {
        title: |l| l.help_keys(),
        lines: &[
            |l| l.help_keys_super(),
            |l| l.help_keys_desktop(),
            |l| l.help_keys_files(),
            |l| l.help_keys_settings(),
            |l| l.help_keys_cover(),
            BLANK,
            |l| l.help_keys_focus(),
            BLANK,
            |l| l.help_keys_app(),
            |l| l.help_keys_arrows(),
            |l| l.help_keys_page(),
            |l| l.help_keys_enter(),
            |l| l.help_keys_esc(),
            |l| l.help_keys_tab(),
            |l| l.help_keys_shift_tab(),
            BLANK,
            |l| l.help_keys_system(),
        ],
    },
    Topic {
        title: |l| l.help_privacy(),
        lines: &[
            |l| l.help_privacy_granted(),
            BLANK,
            |l| l.help_privacy_self(),
        ],
    },
    Topic {
        title: |l| l.help_reading(),
        lines: &[
            |l| l.help_reading_source(),
            BLANK,
            |l| l.help_reading_severity(),
            |l| l.help_reading_info(),
            |l| l.help_reading_warning(),
            |l| l.help_reading_error(),
            |l| l.help_reading_critical(),
            BLANK,
            |l| l.help_reading_redacted(),
            |l| l.help_reading_older(),
        ],
    },
    Topic {
        title: |l| l.help_report(),
        lines: &[
            |l| l.help_report_describe(),
            |l| l.help_report_export(),
            BLANK,
            |l| l.help_report_file(),
        ],
    },
];

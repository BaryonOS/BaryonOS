//! English is the default. Each supported locale supplies every key at compile time.
//! Internal API names, search aliases, user content and stored file names are not translated.
use crate::language::{message_list, MessageList, Resource, Words};
use crate::letters::Fault;
use core::sync::atomic::{AtomicUsize, Ordering};
use fill_once::{from_array, Fields, FillOnce};
macro_rules! catalog {
    ($($key:ident: $en:literal, $nl:literal;)*) => {
        #[derive(Clone, Copy)]
        #[repr(C)] // In the order of the file: see `Fields`.
        pub struct Labels { $(pub $key: &'static str,)* }
        impl Labels {
            /// The names of the messages, in the order of the language file.
            pub const LIST: MessageList = message_list(&[$(stringify!($key),)*]);
            fn read(words: &Words<'static>) -> Option<Self> {
                let mut texts = [""; COUNT];
                for (index, text) in texts.iter_mut().enumerate() {
                    *text = words.get(index)?;
                }
                Some(from_array(texts))
            }
        }
        const COUNT: usize = [$(stringify!($key)),*].len();
        impl Fields<&'static str, COUNT> for Labels {
            const EXAMPLE: &'static Self = &ENGLISH;
            const FIELDS: [&'static &'static str; COUNT] = [$(&Self::EXAMPLE.$key),*];
        }
        pub const ENGLISH: Labels = Labels { $($key:$en,)* };
        pub const DUTCH: Labels = Labels { $($key:$nl,)* };
    }
}

catalog! {
    calc_empty: "Enter a calculation.", "Voer een berekening in.";
    calc_syntax: "Check the calculation.", "Controleer de berekening.";
    calc_zero: "Cannot divide by zero.", "Delen door nul kan niet.";
    calc_range: "Out of range. Up to 10 digits before the decimal point.", "Getal buiten bereik: maximaal 10 gehele cijfers.";
    calc_too_long: "Maximum 256 characters. Your input is kept.", "Maximaal 256 tekens. Je invoer blijft behouden.";
    calc_nesting: "At most 32 levels. Input preserved.", "Maximaal 32 niveaus. Je invoer blijft behouden.";
    calc_invalid: "Use digits, + - * / ( ), and a comma or dot.", "Gebruik cijfers, + - * / ( ) en een komma of punt.";
    calc_limit: "Maximum 256 characters.", "Maximaal 256 tekens.";
    calc_lost: "Input connection lost.", "Invoerverbinding verbroken.";
    calc_paste: "Paste numbers and + - * / ( ) only.", "Plak alleen getallen en + - * / ( ).";
    calc_digits: "Max. 10 digits before the decimal point.", "Maximaal 10 cijfers voor de komma.";
    calc_depth: "At most 32 nested levels.", "Maximaal 32 niveaus.";
    calc_character: "This character is not allowed here.", "Dit teken kan hier niet.";
    previous_result: "Previous result", "Vorig resultaat";
    delete: "Del", "Wis";
    copy_hint: "Ctrl+C to copy the result", "Resultaat: Ctrl+C om te kopiëren";
    select_hint: "Select result · Ctrl+R", "Resultaat selecteren · Ctrl+R";
    rounded: "Rounded to 9 decimal places.", "Afgerond op 9 decimalen.";
    next: "Down for next or current input", "Omlaag: volgende of huidige invoer";
    previous: "Up for previous calculation", "Omhoog: eerdere berekening";
    undo: "Undo · Ctrl+Z", "Ctrl+Z: ongedaan";
    redo: "Redo · Ctrl+Y", "Ctrl+Y: opnieuw";
    undo_redo: "Ctrl+Z Undo · Ctrl+Y Redo", "Ctrl+Z: ongedaan | Ctrl+Y: opnieuw";
    clipboard_copied: "Text copied.", "Tekst gekopieerd.";
    clipboard_empty: "Clipboard is empty.", "Het klembord is leeg.";
    clipboard_selection: "Select text first.", "Selecteer eerst tekst.";
    clipboard_too_long: "Selection too large for the clipboard.", "Selectie te groot voor het klembord.";
    clipboard_unavailable: "Copy or paste failed. Try again.", "Klembordactie mislukt. Probeer opnieuw.";
    language_tag: "en", "nl";
    esc_back: "Back · Esc", "Esc terug";
    search_compact: "Name/content", "Naam/inhoud";
    fs_readonly_device: "Read-only on this device.", "Alleen lezen op dit apparaat.";
    fs_document_opened: "Document opened.", "Document geopend.";
    fs_unsaved_changes: "Unsaved changes.", "Wijzigingen nog niet opgeslagen.";
    fs_saving: "Saving…", "Opslaan…";
    fs_saved_device: "Saved to this device.", "Op dit apparaat opgeslagen.";
    fs_renamed_pending_save: "Renamed. Save to keep the change.", "Naam gewijzigd. Sla op om de wijziging vast te leggen.";
    fs_restored_revision: "Earlier content saved as a new revision.", "Eerdere inhoud als nieuwe revisie opgeslagen.";
    fs_restore_refresh_failed: "Restore saved, but reload failed. Do not edit this old view.", "Herstel opgeslagen, maar opnieuw laden mislukt. Bewerk deze oude weergave niet.";
    fs_needs_save: "Save your changes first, or keep editing.", "Sla eerst je wijzigingen op of ga verder met bewerken.";
    fs_preview_unavailable: "No full text preview. Nothing was restored.", "Geen volledige tekstpreview beschikbaar; er is niets hersteld.";
    fs_search_names_only: "Content search failed. Only names were checked.", "Inhoud kon niet worden doorzocht; alleen namen zijn gecontroleerd.";
    fs_cancelled: "Save cancelled. Your text stays open.", "Opslaan geannuleerd. Je tekst blijft open.";
    fs_input_lost: "Input lost. Your text stays open.", "Invoer verloren. Je tekst blijft open.";
    fs_clipboard_too_long: "This selection does not fit the clipboard yet.", "Deze selectie past nog niet op het klembord.";
    fs_clipboard_unavailable: "Copy or paste interrupted. Try again.", "Kopiëren of plakken onderbroken. Probeer opnieuw.";
    fs_protected_project: "Files cannot open or restore this project yet.", "De app Bestanden kan dit project nog niet openen of terugzetten.";
    fs_protected: "Protected files", "Beveiligde bestanden";
    fs_protected_title: "Protected", "Beveiligd";
    fs_protected_unavailable: "Protected files are unavailable. Other files still work.", "Beveiligde bestanden zijn niet beschikbaar. Andere bestanden werken nog.";
    fs_protected_read_only: "This device cannot save protected files yet. Text stays open.", "Dit apparaat kan nog geen beveiligde bestanden opslaan. Tekst blijft open.";
    fs_protected_full: "No room for a protected file. Empty its Recently deleted.", "Geen plaats voor een beveiligd bestand. Leeg Recent verwijderd bij Beveiligde bestanden.";
    fs_protected_damaged: "This protected file is damaged. It was not opened.", "Dit beveiligde bestand is beschadigd. Het is niet geopend.";
    fs_name_too_long: "This name is too long.", "Deze naam is te lang.";
    fs_invalid_utf8: "This file is not valid UTF-8 text.", "Dit bestand is geen geldige UTF-8-tekst.";
    fs_no_free_object: "No space for a new document.", "Er is geen ruimte voor een nieuw document.";
    fs_readonly_change_denied: "Read-only. Changes are not allowed.", "Alleen lezen: wijzigen is niet toegestaan.";
    fs_content_too_large: "Text does not fit in available space.", "Tekst past niet in de beschikbare ruimte.";
    fs_conflict: "There is a new version. Your text stays open.", "Er is een nieuwe versie. Je tekst blijft open.";
    fs_storage_uncertain: "Save uncertain. Text stays open.", "Opslaan onzeker. Je tekst blijft open.";
    fs_storage_closed: "Storage connection lost. Text stays open.", "Opslagverbinding verbroken. Tekst blijft open.";
    fs_busy: "Saving. Text stays open.", "Opslaan loopt al. Je tekst blijft open.";
    fs_access_denied: "No permission for this document. Nothing changed.", "Geen toestemming voor dit document. Er is niets gewijzigd.";
    fs_foreign_device: "This disk already holds other data. Nothing changed.", "Deze schijf bevat al andere gegevens. Er is niets gewijzigd.";
    fs_no_disk: "No disk found. Files cannot open or save documents.", "Geen schijf gevonden. Bestanden kan geen documenten openen of opslaan.";
    fs_damaged: "Stored data is damaged. Nothing changed.", "Opgeslagen gegevens zijn beschadigd. Er is niets gewijzigd.";
    fs_restart: "The disk could not be checked after sleep. Restart the computer to use your files.", "De schijf kon na de slaapstand niet worden gecontroleerd. Start de computer opnieuw op om je bestanden te gebruiken.";
    fs_full: "Storage full. Not saved. Your text stays open.", "Opslagruimte vol. Niet opgeslagen. Je tekst blijft open.";
    fs_quota: "Your quota is full. Nothing saved. Your text stays open.", "Je opslagruimte is opgebruikt. Niets opgeslagen. Je tekst blijft open.";
    fs_io_failed: "Read or save failed. Nothing confirmed.", "Lezen of opslaan mislukt. Er is niets bevestigd.";
    fs_failed: "Action failed. Your text stays open.", "Handeling mislukt. Je tekst blijft open.";
    fs_restored_compact: "Restored as a new revision.", "Hersteld als nieuwe revisie.";
    fs_restore_refresh_failed_compact: "Restored. Reopen before editing.", "Hersteld; heropen voor je bewerkt.";
    fs_renamed_pending_save_compact: "Renamed. Save to keep it.", "Naam gewijzigd; nog opslaan.";
    fs_needs_save_compact: "Save first, or keep editing.", "Sla eerst op, of bewerk verder.";
    fs_assignment_failed_compact: "Not moved. Reopen and organize.", "Niet verplaatst; heropen en orden.";
    fs_preview_unavailable_compact: "No preview. Nothing restored.", "Geen preview; niets hersteld.";
    fs_search_names_only_compact: "Content search failed. Retry.", "Inhoud zoeken mislukt; herhaal.";
    fs_cancelled_compact: "Save stopped. Text stays open.", "Opslaan gestopt. Tekst blijft open.";
    fs_input_lost_compact: "Input lost. Text open.", "Invoer verloren; tekst open.";
    fs_clipboard_too_long_compact: "Selection too large for clipboard.", "Selectie te groot voor klembord.";
    fs_clipboard_unavailable_compact: "Clipboard error. Try again.", "Klembordfout. Probeer opnieuw.";
    fs_protected_project_compact: "Project not supported yet.", "Project nog niet ondersteund.";
    fs_protected_unavailable_compact: "Protected files unavailable.", "Beveiligde bestanden onbereikbaar.";
    fs_protected_read_only_compact: "Cannot save protected files yet.", "Beveiligd opslaan kan nog niet.";
    fs_protected_full_compact: "Full. Empty Recently deleted.", "Vol. Leeg Recent verwijderd.";
    fs_protected_damaged_compact: "Damaged. File not opened.", "Beschadigd. Niet geopend.";
    fs_invalid_utf8_compact: "Not valid UTF-8 text.", "Geen geldige UTF-8-tekst.";
    fs_no_free_object_compact: "No space for new document.", "Geen ruimte voor nieuw document.";
    fs_readonly_change_denied_compact: "Read-only. Cannot change.", "Alleen lezen: wijzigen kan niet.";
    fs_content_too_large_compact: "Text does not fit in space.", "Tekst past niet in de ruimte.";
    fs_conflict_compact: "New version. Your text stays open.", "Nieuwe versie. Je tekst blijft open.";
    fs_storage_closed_compact: "Storage disconnected. Text open.", "Opslag verbroken. Tekst blijft open.";
    fs_full_compact: "Storage full. Text not saved.", "Opslag vol. Tekst niet opgeslagen.";
    fs_quota_compact: "Quota reached. Text not saved.", "Je ruimte is op. Niet opgeslagen.";
    fs_io_failed_compact: "I/O error. Nothing confirmed.", "Lees- of opslagfout. Niets bevestigd.";
    fs_access_denied_compact: "No permission. Nothing changed.", "Geen toestemming. Niets gewijzigd.";
    fs_foreign_device_compact: "Disk not empty. Nothing changed.", "Schijf niet leeg. Niets gewijzigd.";
    fs_no_disk_compact: "No disk found.", "Geen schijf gevonden.";
    fs_damaged_compact: "Data damaged. Nothing changed.", "Data beschadigd. Niets gewijzigd.";
    fs_restart_compact: "Restart to use your files.", "Start opnieuw op voor je bestanden.";
    fs_failed_compact: "Failed. Your text stays open.", "Mislukt. Je tekst blijft open.";
    desktop: "Desktop", "Bureaublad";
    windows: "Windows", "Vensters";
    sign_out: "Sign out", "Afmelden";
    files: "Files", "Bestanden";
    projects: "Projects", "Projecten";
    menu: "Menu", "Menu";
    search: "Search", "Zoeken";
    documents: "Documents", "Documenten";
    new: "New", "Nieuw";
    new_document: "New document", "Nieuw document";
    editor_back: "Back", "Terug";
    editor_read: "Read", "Lezen";
    editor_write: "Write", "Schrijven";
    editor_read_f4: "Read · F4", "Lezen · F4";
    editor_write_f4: "Write · F4", "Schrijven · F4";
    editor_cancel: "Cancel", "Annuleren";
    editor_save: "Save", "Opslaan";
    editor_cancel_save: "Cancel save", "Opslaan annuleren";
    editor_rename: "Rename", "Hernoemen";
    editor_organize: "Organize", "Ordenen";
    editor_history: "History", "Geschiedenis";
    editor_rename_hint: "Rename · F2", "Naam wijzigen · F2";
    editor_history_hint: "Version history · Alt+H", "Versiegeschiedenis · Alt+H";
    editor_actions: "Document actions", "Documentacties";
    editor_open_actions: "Open document actions", "Documentacties openen";
    editor_document: "Document", "Document";
    editor_name: "Document name", "Documentnaam";
    editor_name_taken: "Name in use. Choose another", "Naam in gebruik. Kies een andere";
    editor_select_all: "Select all", "Alles selecteren";
    editor_on_device: "On this device", "Op dit apparaat";
    editor_read_mode: "Reading mode", "Lezen, zonder bewerken";
    editor_edit_mode: "Read and edit", "Lezen en bewerken";
    editor_read_only: "Read only", "Alleen lezen";
    editor_revision: "Revision", "Revisie";
    editor_discard: "Discard changes", "Wijzigingen verwerpen";
    editor_unsaved: "Unsaved changes", "Onopgeslagen wijzigingen";
    editor_close_app: "Close app", "App sluiten";
    editor_save_or_discard: "Save or discard your changes.", "Sla je wijzigingen op of verwerp ze.";
    editor_save_or_return: "Save your changes or go back.", "Sla je wijzigingen op of ga terug.";
    fs_unreadable_name: "Unreadable name", "Naam niet leesbaar";
    fs_item: "Document · On this device", "Document · Op dit apparaat";
    fs_view_versions: "View versions", "Versies bekijken";
    fs_no_matches: "No results", "Geen resultaten";
    fs_change_query: "Change or clear your search.", "Pas je zoekopdracht aan of wis deze.";
    fs_change_query_short: "Change your search.", "Pas je zoektekst aan.";
    fs_create_short: "Create your first document.", "Maak je eerste document.";
    fs_recent: "Recently deleted", "Recent verwijderd";
    fs_recent_short: "Deleted", "Verwijderd";
    fs_recent_hint: "Recently deleted · Alt+R", "Recent verwijderd · Alt+R";
    fs_deleted_empty: "No recently deleted files.", "Niets recent verwijderd.";
    fs_restore: "Restore", "Terugzetten";
    fs_purge: "Delete permanently", "Definitief verwijderen";
    fs_purge_short: "Delete forever", "Definitief wissen";
    fs_erase: "Erase", "Wissen";
    fs_delete: "Delete", "Verwijderen";
    fs_moved_to_deleted: "Moved to Recently deleted.", "Verplaatst naar Recent verwijderd.";
    fs_undeleted: "Restored.", "Teruggezet.";
    fs_purge_refresh_failed: "Deleted. Refresh failed.", "Verwijderd. Vernieuwen mislukt.";
    fs_purged: "Permanently deleted.", "Definitief verwijderd.";
    fs_deleted_help: "Enter restores. Shift+Delete asks to erase.", "Enter zet terug. Shift+Delete wist na bevestiging.";
    fs_purge_title: "Delete permanently?", "Definitief verwijderen?";
    fs_purge_warning: "Removes all versions. Traces can stay on disk.", "Verwijdert alle versies. Sporen kunnen op de schijf blijven.";
    fs_refresh: "Refresh", "Vernieuwen";
    fs_previous: "Previous files", "Vorige bestanden";
    fs_next: "Next files", "Volgende bestanden";
    editor_previous: "Previous version", "Vorige versie";
    editor_earlier: "Earlier version", "Eerdere versie";
    editor_all: "All documents", "Alle documenten";
    editor_return: "Back without changes", "Terug zonder wijzigen";
    editor_restore: "Restore as new version", "Herstel als nieuwe versie";
    editor_apply_name: "Apply name", "Naam toepassen";
    editor_apply: "Apply", "Toepassen";
    editor_rename_title: "Name your document", "Een naam voor je document";
    editor_rename_help: "The name is saved with the text.", "De naam wordt samen met je tekst opgeslagen.";
    editor_versions: "Version history", "Versiegeschiedenis";
    editor_restore_help: "Restores text and name. Keeps two earlier versions.", "Herstelt tekst en naam. Bewaart twee eerdere versies.";
    editor_no_preview: "Full preview unavailable. Nothing was restored.", "Geen volledige tekstpreview beschikbaar. Er is niets hersteld.";
    editor_of: "of", "van";
    search_files: "Search by name or content", "Zoek op naam of inhoud";
    search_hint: "Search by name or content · Ctrl+F", "Zoek op naam of inhoud · Ctrl+F";
    device: "This device", "Dit apparaat";
    ready: "Your files on this device.", "Je bestanden op dit apparaat.";
    empty: "No documents yet", "Nog geen documenten";
    create_first: "Create a document to get started.", "Maak een document om aan de slag te gaan.";
    load_failed: "Could not load your files.", "Je bestanden konden niet worden geladen.";
    loading: "Loading your files…", "Je bestanden worden geladen…";
    choose_project: "Choose a project", "Kies een project";
    back_files: "Back to Files", "Terug naar Bestanden";
    move_project: "Add to project · Ctrl+G", "Aan project toevoegen · Ctrl+G";
    project_name: "Project name", "Projectnaam";
    new_project: "New project", "Nieuw project";
    no_project: "No project", "Zonder project";
    save_project: "Save in project", "Opslaan in project";
    saved_project: "Document saved in the project.", "Document opgeslagen in het project.";
    assignment_failed: "Project saved. Document unchanged. Reopen it before trying again.", "Project opgeslagen. Document ongewijzigd. Open het opnieuw en probeer het nog eens.";
    pick_project: "Choose a project or name a new one.", "Kies een project of geef een nieuw project een naam.";
    organize: "Organize files", "Bestanden ordenen";
    browse: "View all files, unassigned documents or a project.", "Bekijk alle bestanden, losse documenten of een project.";
    empty_files: "No documents yet. Create one in Files.", "Nog geen documenten. Maak je eerste in Bestanden.";
    open_files: "Open Files to load your library.", "Open Bestanden om je bibliotheek te laden.";
    search_prompt: "Search…", "Zoeken…";
    desktop_title: "Baryon OS · Desktop", "Baryon OS · Bureaublad";
    resume_desktop: "Continue where you left off", "Verder waar je was";
    vm_guest: "Guest · VM test", "Gast · VM-test";
    device_documents: "Documents on this device", "Documenten op dit apparaat";
    library: "Your library", "Je bibliotheek";
    open_action: "Open", "Openen";
    storage_error: "Storage error", "Opslagfout";
    no_space: "No space", "Geen ruimte";
    failed: "Failed.", "Mislukt.";
    no_matching_documents: "No documents match this search.", "Geen documenten voor deze zoekopdracht.";
    empty_short: "Empty", "Nog leeg";
    open_app: "Open app", "Open app";
    document_ready: "Document ready", "Document gereed";
    no_app_found: "No app found", "Geen app gevonden";
    short_weekdays: "Mon Tue Wed Thu Fri Sat Sun", "ma di wo do vr za zo";
    short_months: "Jan Feb Mar Apr May Jun Jul Aug Sep Oct Nov Dec", "jan feb mrt apr mei jun jul aug sep okt nov dec";
    minimized: "Minimized", "Geminimaliseerd";
    not_installed: "This app is not in this image.", "Deze app staat niet in deze opstartimage.";
    not_responding: "Window not responding", "Dit venster reageert niet";
    window_unavailable: "Window unavailable", "Venster niet beschikbaar";
    switch_unavailable: "Unavailable", "Niet beschikbaar";
    switch_selected: "Selected", "Geselecteerd";
    switch_open: "Open window", "Open venster";
    switch_hint: "Tab to select · Release Alt or press Enter · Esc to cancel", "Tab kiezen · Alt los / Enter openen · Esc terug";
    windows_hint: "Tab to select · Enter to open · Esc to cancel", "Tab kiezen · Enter openen · Esc terug";
    no_windows: "No windows open.", "Geen vensters open.";
    dismiss_notice: "Dismiss", "Verwijderen";
    no_notifications: "No notifications", "Geen meldingen";
    notice_hint: "Tab to select · Delete to dismiss · Esc to close", "Tab kiezen · Delete verwijderen · Esc terug";
    minimize_window: "Minimize", "Minimaliseren";
    arrange_windows: "Arrange windows", "Vensters schikken";
    show_windows: "Show all windows", "Alle vensters tonen";
    focus_window: "Focus this window", "Dit venster activeren";
    close_window: "Close · Alt+F4", "Sluiten · Alt+F4";
    move_window: "Move · Alt+F7", "Alt+F7 · Verplaatsen";
    resume_work: "OPEN WINDOWS", "OPEN VENSTERS";
    find_window: "Search open windows", "Zoek in open vensters";
    no_matching_window: "No matching windows", "Geen passende vensters";
    enter_key: "Enter", "Enter";
    choose_window: "Arrow keys to select · Enter to open", "Pijltjes kiezen · Enter activeren";
    internet_unverified: "Internet access has not been verified.", "Internettoegang is niet vastgesteld.";
    closed: "This app is closed.", "Deze app is gesloten.";
    theme_changed: "Appearance changed for this session.", "Weergave aangepast voor deze sessie.";
    rights_error: "Cannot retrieve permissions right now.", "Toegangsrechten kunnen nu niet worden opgehaald.";
    recovery_error: "Recovery settings are currently unavailable.", "Herstelinstellingen zijn nu niet beschikbaar.";
    lock_welcome: "Welcome", "Welkom";
    clock_utc: "System time · UTC", "Systeemtijd · UTC";
    clock_missing: "Date and time not available yet", "Datum en tijd nog niet beschikbaar";
    locked: "Locked", "Vergrendeld";
    long_weekdays: "Monday Tuesday Wednesday Thursday Friday Saturday Sunday", "maandag dinsdag woensdag donderdag vrijdag zaterdag zondag";
    long_months: "January February March April May June July August September October November December", "januari februari maart april mei juni juli augustus september oktober november december";
    select_user: "Who is signing in?", "Wie meldt zich aan?";
    sign_in: "Sign in", "Aanmelden";
    session: "Session", "Sessie";
    pick_local_profile: "Pick a profile on this device.", "Kies een profiel op dit apparaat.";
    guest_no_keys: "Public VM guest · no personal keys", "Openbare VM-gast · geen persoonlijke sleutels";
    local_profile: "Local profile on this device", "Lokaal profiel op dit apparaat";
    no_account_service: "No account service yet. Do not enter a password.", "Nog geen accountdienst. Voer geen wachtwoord in.";
    public_session: "Public VM test session", "Openbare VM-testsessie";
    guest_entry: "VM guest · public test session", "VM-gast · openbare testsessie";
    no_linked_user: "Local user · not linked yet", "Lokale gebruiker · nog niet gekoppeld";
    new_profile: "New profile", "Nieuw profiel";
    back_to_lock: "Back to lock screen", "Terug naar vergrendelscherm";
    open_guest: "Open test session", "Open testsessie";
    password: "Password", "Wachtwoord";
    fingerprint_missing: "Fingerprint · no sensor available", "Vingerafdruk · geen sensor beschikbaar";
    fido_missing: "FIDO2 key · service unavailable", "FIDO2-sleutel · dienst niet beschikbaar";
    sign_in_unavailable: "Sign-in is unavailable right now.", "Aanmelden is nu niet beschikbaar.";
    checking: "Checking…", "Even controleren…";
    wrong_password: "That password did not match.", "Dat wachtwoord klopt niet.";
    sign_in_timeout: "That took too long. Try again.", "Het duurde te lang. Probeer het opnieuw.";
    enter_password: "Type your password.", "Typ je wachtwoord.";
    method_unavailable: "Unavailable. Your session stays locked.", "Niet beschikbaar. Je sessie blijft vergrendeld.";
    retry_prefix: "Please wait ", "Wacht nog ";
    retry_suffix: " s", " s";
    device_storage: "Storage: on this device", "Opslag: op dit apparaat";
    language_input: "Language: English · keyboard and mouse", "Taal: Nederlands · toetsenbord en muis";
    setup_language: "Language and input", "Taal en invoer";
    profile_name: "Profile name", "Profielnaam";
    setup_storage: "Storage", "Opslag";
    summary: "Summary", "Samenvatting";
    create_here: "Create a local profile on this device.", "Maak een lokaal profiel op dit apparaat.";
    change_language_later: "Change the language later in Settings.", "Wijzig de taal later in Instellingen.";
    name_prompt: "Choose a name for this profile.", "Hoe heet dit profiel?";
    choose_password: "Choose a password and confirm it.", "Kies een wachtwoord en bevestig het.";
    no_vendor: "No vendor account needed.", "Een account bij de leverancier is niet nodig.";
    verify_choices: "Check the choices and create the profile.", "Controleer de keuzes en maak het profiel aan.";
    enter_profile_name: "Enter a profile name.", "Voer een profielnaam in.";
    set_password: "Enter a password.", "Voer een wachtwoord in.";
    password_mismatch: "Passwords do not match", "Wachtwoorden komen niet overeen";
    profile_prefix: "Profile name: ", "Profielnaam: ";
    profile_created: "Profile created. Sign in.", "Profiel aangemaakt. Meld je aan.";
    setup_unavailable: "Profile creation is unavailable in this build.", "In deze versie kun je nog geen profiel aanmaken.";
    setup_failed: "Could not create the profile.", "Profiel aanmaken is niet gelukt.";
    setup_next: "Next", "Volgende";
    confirm_password: "Confirm password", "Bevestig wachtwoord";
    create_profile: "Create profile", "Profiel aanmaken";
    permission_example: "Example request. No access will be granted.", "Voorbeeldaanvraag. Er wordt geen toegang verleend.";
    broker_missing: "Grant access · service unavailable", "Toegang verlenen · dienst niet beschikbaar";
    animations_off: "This view has no animations.", "Deze weergave heeft geen animaties.";
    service_missing: "The system service is unavailable.", "De systeemdienst is niet beschikbaar.";
    settings_defaulted: "No saved settings found. Defaults are in use.", "Geen opgeslagen instellingen gevonden. Standaardwaarden worden gebruikt.";
    reset_settings: "Restore defaults", "Standaard herstellen";
    undo_reset: "Undo reset", "Herstel ongedaan maken";
    settings_already_default: "Defaults already in use.", "Standaardwaarden al actief.";
    settings_reset: "Defaults restored.", "Standaardwaarden hersteld.";
    settings_restored: "Previous settings restored.", "Vorige instellingen hersteld.";
    settings_not_saved: "The setting could not be saved.", "De instelling kon niet worden opgeslagen.";
    welcome: "Welcome to Baryon OS", "Welkom bij Baryon OS";
    product: "Baryon OS", "Baryon OS";
    settings: "Settings", "Instellingen";
    orbit: "Orbit, dock", "Orbit, dock";
    haven: "Haven", "Haven";
    calculator: "Calculator", "Rekenmachine";
    photos: "Photos", "Foto's";
    sheets: "Spreadsheets", "Spreadsheets";
    diagnostics: "Diagnostics", "Diagnostiek";
    tools: "Tools", "Gereedschap";
    downloads: "Downloads", "Downloads";
    move_hint: "Move · Arrows 16 px · Shift+arrows 1 px · Enter to keep · Esc to cancel", "Verplaatsen · Pijlen 16 px · Shift+pijlen 1 px · Enter bewaren · Esc terug";
    move_hint_short: "Move · Enter to keep · Esc to cancel", "Verplaatsen · Enter bewaren · Esc terug";
    quantum_run: "Run local quantum simulation", "Lokale quantumsimulatie starten";
    quantum_running: "Quantum simulation started", "Quantumsimulatie gestart";
    quantum_busy: "Quantum simulation already running", "Quantumsimulatie loopt al";
    quantum_result: "Simulation", "Simulatie";
    quantum_failed: "Simulation unavailable", "Simulatie niet beschikbaar";
    launcher_hint: "Choose an app or type to search.", "Kies een app of typ om te zoeken.";
    search_empty: "No matches. Try a different name.", "Geen resultaat. Probeer een andere naam.";
    cover_screen: "Cover screen", "Scherm afschermen";
    cover_preview: "Cover screen · VM preview", "Scherm afschermen · VM-preview";
    back_desktop: "Back to Desktop", "Terug naar bureaublad";
    open_desktop: "Opening Desktop", "Bureaublad openen";
    desktop_ready: "Your local desktop will appear.", "Je lokale bureaublad wordt geopend.";
    search_detail: "Apps, settings and actions", "Apps, instellingen en acties";
    search_apps: "Search apps, settings or actions", "Zoek apps, instellingen of acties";
    open_documents: "Open documents", "Documenten openen";
    files_access: "File access", "Toegang tot bestanden";
    app_files: "App · Files", "App · Bestanden";
    selected_file: "Files · Selected document", "Bestanden · Gekozen document";
    read_action: "Read · This device", "Lezen · Dit apparaat";
    once: "This action only · Revocable", "Alleen deze handeling · Intrekbaar";
    network_unavailable: "Network unavailable", "Netwerk niet beschikbaar";
    network_down: "No network", "Geen netwerk";
    network_wait: "Getting an address", "Adres verkrijgen";
    network_up: "Network connected", "Netwerk verbonden";
    network_starting: "The network service is starting.", "De netwerkdienst start.";
    network_stopped: "The network service stopped. Restart the computer to use the network.", "De netwerkdienst is gestopt. Start de computer opnieuw op om het netwerk te gebruiken.";
    network_no_adapter: "No working network adapter found.", "Geen werkende netwerkadapter gevonden.";
    network_no_cable: "The network cable is not connected.", "De netwerkkabel is niet aangesloten.";
    network_name_server: "Name server", "Naamserver";
    network_time_left: "Address valid for", "Adres geldig voor";
    notifications: "Notifications · Alt+N", "Meldingen · Alt+N";
    clipboard_cleared: "Clipboard cleared", "Klembord leeg";
    clipboard_copy: "Text copied", "Tekst gekopieerd";
    paste_offered: "Paste offered", "Plakken aangeboden";
    no_copy: "No copied text", "Geen gekopieerde tekst";
    clipboard_cancelled: "Clipboard action expired", "Klembordactie vervallen";
    switch_window: "SWITCH WINDOW", "WISSEL VAN VENSTER";
    system_notifications: "System notifications", "Systeemmeldingen";
    clipboard_title: "Clipboard · This device", "Klembord · Op dit apparaat";
    system: "System", "Systeem";
    settings_device: "Device", "Apparaat";
    settings_connections: "Connections and data", "Verbindingen en gegevens";
    settings_workspace: "Workspace", "Werkruimte";
    settings_maintenance: "Maintenance", "Onderhoud";
    devices: "Devices", "Apparaten";
    internet: "Network and internet", "Netwerk en internet";
    display: "Display", "Weergave";
    users: "Users", "Gebruikers";
    storage: "Storage and NAS", "Opslag en NAS";
    time_language: "Time and language", "Tijd en taal";
    accessibility: "Accessibility", "Toegankelijkheid";
    privacy: "Privacy and security", "Privacy en beveiliging";
    find_settings: "Search settings", "Zoek in Instellingen";
    about: "About Baryon OS", "Over Baryon OS";
    about_alias: "About BaryonOS", "Over BaryonOS";
    dark: "Theme · Dark", "Thema · Donker";
    light: "Theme · Light", "Thema · Licht";
    contrast: "Theme · High contrast", "Thema · Hoog contrast";
    reduce_on: "Reduce motion · On", "Beweging verminderen · Aan";
    reduce: "Reduce motion · Off", "Beweging verminderen · Uit";
    pointer_standard: "Pointer size · Standard", "Aanwijzergrootte · Standaard";
    pointer_large: "Pointer size · Large", "Aanwijzergrootte · Groot";
    pointer_extra_large: "Pointer size · Extra large", "Aanwijzergrootte · Extra groot";
    keep_pointer_on: "Keep pointer visible · On", "Aanwijzer altijd tonen · Aan";
    keep_pointer: "Keep pointer visible · Off", "Aanwijzer altijd tonen · Uit";
    primary_left: "Primary mouse button · Left", "Primaire muisknop · Links";
    primary_right: "Primary mouse button · Right", "Primaire muisknop · Rechts";
    blank_never: "Blank screen · Never", "Zwart scherm · Nooit";
    blank_1: "Blank screen · After 1 minute", "Zwart scherm · Na 1 minuut";
    blank_5: "Blank screen · After 5 minutes", "Zwart scherm · Na 5 minuten";
    blank_15: "Blank screen · After 15 minutes", "Zwart scherm · Na 15 minuten";
    blank_60: "Blank screen · After 60 minutes", "Zwart scherm · Na 60 minuten";
    lock_1: "Automatic lock · After 1 minute", "Automatisch vergrendelen · Na 1 minuut";
    lock_5: "Automatic lock · After 5 minutes", "Automatisch vergrendelen · Na 5 minuten";
    lock_15: "Automatic lock · After 15 minutes", "Automatisch vergrendelen · Na 15 minuten";
    lock_60: "Automatic lock · After 60 minutes", "Automatisch vergrendelen · Na 60 minuten";
    pointer_changed: "Pointer setting changed.", "Aanwijzerinstelling aangepast.";
    permissions: "View permissions", "Toegangsrechten bekijken";
    recovery: "Recovery settings", "Herstelinstellingen";
    lock: "Lock screen", "Scherm vergrendelen";
    switch_user: "Switch user", "Gebruiker wisselen";
    unavailable: "App unavailable", "App niet beschikbaar";
    shutdown: "Shut down", "Afsluiten";
    restart: "Restart", "Opnieuw opstarten";
    storage_not_ready: "Storage not ready. Esc to return.", "Opslag niet gereed. Esc om terug te gaan.";
    app_stop_timeout: "App did not close. Esc to return.", "App bleef open. Esc om terug te gaan.";
    close: "Close", "Sluiten";
    choose_category: "Choose a category or change the search.", "Kies een categorie of pas je zoekopdracht aan.";
    session_controls: "Controls for this session.", "Bediening van de huidige sessie.";
    display_scope: "Light and high contrast apply to the desktop and supported apps.", "Licht en hoog contrast gelden voor het bureaublad en ondersteunde apps.";
    apps_scope: "Apps included in this boot image.", "Apps in de huidige opstartimage.";
    profile_scope: "Only the account service can open profiles.", "Een profiel wordt alleen via de accountdienst geopend.";
    storage_scope: "Open your documents in Files.", "Open je documenten in Bestanden.";
    temporary: "These choices are lost after restart.", "Deze keuzes gaan verloren na een herstart.";
    saved: "These choices are kept after restart.", "Deze keuzes blijven na een herstart bewaard.";
    no_access: "Access information is unavailable.", "Toegangsgegevens zijn nu niet beschikbaar.";
    identity: "Baryon OS · Orbital v2 · Native Rust", "Baryon OS · Orbital v2 · Native Rust";
    no_settings: "These settings are unavailable.", "Deze instellingen zijn nu niet beschikbaar.";
    no_results: "No settings found.", "Geen instellingen gevonden.";
    language: "Language · English", "Taal · Nederlands";
    input: "Keyboard and mouse", "Toetsenbord en muis";
    guest_warning: "VM preview · Screen controls do not secure an account", "VM-preview · schermbediening is geen accountbeveiliging";
    search_actions: "Search & actions", "Zoeken en acties";
    on_screen_keyboard: "On-screen keyboard", "Schermtoetsenbord";
    system_keyboard: "System keyboard", "Systeemtoetsenbord";
    space: "Space", "Spatie";
    hide_keyboard: "Hide keyboard", "Toetsenbord verbergen";
    move_left: "Move left", "Naar links";
    move_right: "Move right", "Naar rechts";
    shift: "Shift", "Shift";
    backspace: "Backspace", "Backspace";
    keyboard_letters: "Letters", "Letters";
    keyboard_numbers: "Numbers", "Cijfers";
    keyboard_symbols: "Symbols", "Symbolen";
    power: "Power", "Aan/uit";
    fs_answer_question: "Answer the question on the screen.", "Beantwoord de vraag op het scherm.";
    fs_not_allowed: "Not allowed. Nothing changed.", "Niet toegestaan. Er is niets gewijzigd.";
    editor_export: "Export", "Exporteren";
    editor_export_hint: "Export unprotected copy · Ctrl+G", "Onbeveiligde kopie exporteren · Ctrl+G";
    fs_damaged_not_searched: "A damaged file was not searched.", "Een beschadigd bestand is niet doorzocht.";
    fs_ask_later: "Asked too often. Try again in a few minutes.", "Te vaak gevraagd. Probeer het over een paar minuten opnieuw.";
    fs_damaged_not_searched_compact: "A damaged file was not searched.", "Beschadigd bestand niet doorzocht.";
    fs_ask_later_compact: "Asked too often. Try again later.", "Te vaak gevraagd. Probeer het later.";
    ask_restore: "Restore an older version?", "Oudere versie terugzetten?";
    ask_recover: "Recover a damaged file?", "Beschadigd bestand herstellen?";
    ask_export: "Export without protection?", "Exporteren zonder beveiliging?";
    ask_detail: "Files asks for your permission, for this one action.", "De app Bestanden vraagt je toestemming, voor deze ene handeling.";
    ask_unverified: "Protected file · name not verified", "Beveiligd bestand · naam niet bevestigd";
    ask_restore_effect: "The current version stays available as an older one.", "De huidige versie blijft beschikbaar als oudere versie.";
    ask_recover_effect: "The newest version cannot be read.", "De nieuwste versie is niet te lezen.";
    ask_export_effect: "Anyone who gets the copy can read it.", "Iedereen die de kopie krijgt, kan die lezen.";
    ask_export_original: "The protected file does not change.", "Het beveiligde bestand verandert niet.";
    ask_allow_restore: "Restore this version", "Deze versie terugzetten";
    ask_allow_recover: "Recover this version", "Deze versie herstellen";
    ask_allow_export: "Export without protection", "Exporteren zonder beveiliging";
    sign_in_paused: "Please wait before you try again.", "Wacht even voordat je het opnieuw probeert.";
    sign_in_ready: "You can try again.", "Je kunt het opnieuw proberen.";
    unlock: "Unlock", "Ontgrendelen";
    another_user: "Another user", "Andere gebruiker";
    show_password: "Show password", "Wachtwoord tonen";
    caps_lock_on: "Caps Lock is on.", "Caps Lock staat aan.";
    device_started: "This device has started", "Dit apparaat is gestart";
    signed_out: "Signed out", "Afgemeld";
    not_signed_in: "Not signed in yet", "Nog niet aangemeld";
    keyboard_layout: "Keyboard: English (US)", "Toetsenbord: Engels (VS)";
    sign_in_failed: "Sign-in failed. Try again.", "Aanmelden is mislukt. Probeer het opnieuw.";
    sign_in_no_chip: "Sign-in is unavailable. The security chip does not respond.", "Aanmelden kan niet. De beveiligingschip reageert niet.";
    sign_in_chip_removed: "Sign-in is unavailable. The security chip is missing.", "Aanmelden kan niet. De beveiligingschip ontbreekt.";
    password_length: "Use 8 to 128 characters.", "Gebruik 8 tot 128 tekens.";
    fs_compared_again: "The file changed. Check the differences and choose a version again.", "Het bestand is gewijzigd. Bekijk de verschillen en kies opnieuw een versie.";
    fs_version_gone: "That version is no longer kept. Choose a version.", "Die versie wordt niet meer bewaard. Kies een versie.";
    fs_compared_again_compact: "File changed. Choose again.", "Bestand gewijzigd. Kies opnieuw.";
    fs_version_gone_compact: "Version no longer kept.", "Versie niet meer bewaard.";
    compare: "Comparison", "Vergelijking";
    compare_current: "Current", "Huidig";
    compare_proposed: "Proposed", "Voorstel";
    compare_line: "Line", "Regel";
    compare_same: "Unchanged", "Ongewijzigd";
    compare_changed: "Changed", "Gewijzigd";
    compare_spacing: "Only spaces or line ends differ", "Alleen spaties of regeleinden verschillen";
    compare_unknown: "Not known for this version", "Niet bekend voor deze versie";
    compare_name: "Name", "Naam";
    compare_only_current: "Only in current", "Alleen in huidige versie";
    compare_only_proposed: "Only in proposed", "Alleen in voorstel";
    compare_none: "No differences in the text", "Geen verschillen in de tekst";
    compare_count: "Differences:", "Verschillen:";
    compare_unreadable: "The current file is not readable as text", "Het huidige bestand is niet leesbaar als tekst";
    compare_whole: "Whole text", "Hele tekst";
    compare_empty: "(empty line)", "(lege regel)";
    compare_previous: "Previous lines", "Vorige regels";
    compare_next: "Next lines", "Volgende regels";
    storage_unconfirmed: "Changes may be lost. Shut down or restart again to continue.", "Wijzigingen kunnen verloren gaan. Herhaal je keuze om door te gaan.";
    conflict_choose: "Choose", "Kiezen";
    conflict_title: "Which version stays?", "Welke versie blijft?";
    conflict_help: "Use stored drops your unsaved text for good.", "'Bestand gebruiken' wist je niet-opgeslagen tekst voorgoed.";
    conflict_compact: "Use stored erases your text", "'Bestand gebruiken' wist je tekst";
    conflict_both: "Keep both", "Beide behouden";
    conflict_mine: "Keep mine", "Mijn tekst houden";
    conflict_stored: "Use stored", "Bestand gebruiken";
    conflict_yours: "Yours", "Van jou";
    conflict_theirs: "Stored", "In bestand";
    conflict_only_yours: "Only in yours", "Alleen in die van jou";
    conflict_only_stored: "Only in stored", "Alleen in bestand";
    conflict_gone: "The stored file is gone or cannot be shown. You can keep your text as a new file.", "Het bestand is weg of niet te tonen. Je kunt je tekst als nieuw bestand opslaan.";
    conflict_copy: " (copy)", " (kopie)";
    conflict_both_help: "Your text becomes a new file.", "Je tekst wordt een nieuw bestand.";
    conflict_mine_help: "The stored version moves to the history.", "De versie in het bestand gaat naar de geschiedenis.";
    private_typing: "Private typing", "Privé typen";
    app_stop_locked: "An app did not close. Sign in to see why.", "Een app sloot niet. Meld je aan om te zien waarom.";
    storage_busy: "The disk is still busy. Try again.", "De schijf is nog bezig. Probeer het opnieuw.";
    ins_plan: "Your plan", "Je plan";
    ins_nothing_written: "Nothing is written before you agree.", "Er wordt niets geschreven voordat je akkoord gaat.";
    ins_place: "Where", "Waar";
    ins_no_place: "Choose the drive for Baryon OS.", "Kies de schijf voor Baryon OS.";
    ins_lost: "The drive you chose has changed or is gone. Choose again.", "De gekozen schijf is veranderd of weg. Kies opnieuw.";
    ins_change: "Change", "Wijzigen";
    ins_where: "Where?", "Waar?";
    ins_looking: "Looking at the drives in this device.", "De schijven in dit apparaat worden bekeken.";
    ins_no_drives: "No drive was found.", "Er is geen schijf gevonden.";
    ins_empty: "Seems empty", "Lijkt leeg";
    ins_interrupted: "Installing was stopped here before.", "Installeren is hier eerder gestopt.";
    ins_read_first: "First the whole drive is read. If something is on it, nothing is written.", "Eerst wordt de hele schijf gelezen. Staat er iets op, dan wordt er niets geschreven.";
    ins_use: "Use this drive", "Deze schijf gebruiken";
    ins_chosen: "Chosen", "Gekozen";
    ins_look: "Look again", "Opnieuw kijken";
    ins_earlier: "Previous drives", "Vorige schijven";
    ins_later: "More drives", "Meer schijven";
    ins_installing: "Installing", "Installeren";
    ins_leave_on: "Leave the device on and the installation drive in.", "Laat het apparaat aan en de installatieschijf erin.";
    ins_stop: "Stop", "Stoppen";
    ins_stopping: "Stopping. Please wait.", "Bezig met stoppen. Even wachten.";
    ins_to_plan: "Look at the plan again", "Het plan weer bekijken";
    ins_unchanged: "Nothing was written to this drive.", "Er is niets op deze schijf geschreven.";
    ins_incomplete: "Baryon OS is not complete on this drive.", "Baryon OS staat niet compleet op deze schijf.";
    ins_no_files: "No files of yours were on it.", "Er stonden geen bestanden van jou op.";
    ins_unclear: "It is not certain what is on this drive now. Restart to look again.", "Het is niet zeker wat er nu op deze schijf staat. Start opnieuw op om opnieuw te kijken.";
    ins_complete: "Baryon OS is installed", "Baryon OS is geïnstalleerd";
    ins_take_out: "Take the installation drive out. Then restart.", "Haal de installatieschijf eruit. Start daarna opnieuw op.";
    ins_why_medium: "Baryon OS starts from this drive now.", "Baryon OS start nu vanaf deze schijf.";
    ins_why_not_empty: "This drive is not empty, or a part of it cannot be read. Nothing is written to it.", "Deze schijf is niet leeg, of een deel ervan is niet te lezen. Er wordt niets op geschreven.";
    ins_why_unreadable: "This drive does not answer. Nothing is written to it.", "Deze schijf reageert niet. Er wordt niets op geschreven.";
    ins_why_small: "This drive is too small. Needed:", "Deze schijf is te klein. Nodig:";
    ins_why_twice: "This drive cannot be told apart from another one.", "Deze schijf is niet van een andere te onderscheiden.";
    ins_part_scan: "Read the whole drive", "De hele schijf lezen";
    ins_part_write: "Write the system", "Het systeem schrijven";
    ins_part_check: "Check what was written", "Controleren wat is geschreven";
    ins_part_finish: "Make the start ready", "Het opstarten klaarzetten";
    ins_changed: "The drive is not the same any more", "De schijf is niet meer dezelfde";
    ins_changed_what: "It was changed or replaced after you agreed.", "Hij is veranderd of vervangen nadat je akkoord ging.";
    ins_not_blank: "Something is on this drive", "Er staat iets op deze schijf";
    ins_not_blank_what: "It was found when the whole drive was read.", "Dat bleek bij het lezen van de hele schijf.";
    ins_medium: "The installation drive cannot be read", "De installatieschijf is niet te lezen";
    ins_medium_what: "A part of it is damaged or it was taken out.", "Een deel ervan is beschadigd of de schijf is eruit gehaald.";
    ins_errors: "The drive in this device gives errors", "De schijf in dit apparaat geeft fouten";
    ins_errors_what: "It could not keep what was written.", "Hij kon niet bewaren wat is geschreven.";
    ins_differs_what: "It returned something else than what was written.", "Hij gaf iets anders terug dan wat is geschreven.";
    ins_stopped: "You stopped installing", "Je hebt het installeren gestopt";
    ins_refused: "Installing did not start", "Het installeren is niet begonnen";
    ins_refused_what: "The system did not allow writing to this drive.", "Het systeem stond schrijven op deze schijf niet toe.";
    ins_silent: "There is no answer", "Er komt geen antwoord";
    ins_silent_what: "The part of the system that installs does not say what it does.", "Het deel van het systeem dat installeert, meldt niet wat het doet.";
    ins_install_on: "Install on", "Installeren op";
    ins_again_on: "Install again on", "Opnieuw installeren op";
    ins_done: "Done", "Klaar";
    ins_now: "Now", "Nu bezig";
    ins_to_come: "Still to come", "Komt nog";
    ins_too_many: "There are too many drives to show. Take some out and look again.", "Er zijn te veel schijven om te tonen. Haal er een paar weg en kijk opnieuw.";
    ins_may_start: "It is not certain if Baryon OS is complete on this drive. Take the installation drive out and restart to see.", "Het is niet zeker of Baryon OS compleet op deze schijf staat. Haal de installatieschijf eruit en start opnieuw op om het te zien.";
    ins_no_restart: "The restart did not begin. Try again.", "Opnieuw opstarten is niet begonnen. Probeer het opnieuw.";
    ins_try_again: "To try again, restart with the installation drive in.", "Start opnieuw op met de installatieschijf erin om het nog eens te proberen.";
    recovery_key: "Your recovery key", "Je herstelsleutel";
    recovery_key_why: "It opens your files when you forget your password. Write it on paper.", "It opens your files when you forget your password. Write it on paper.";
    recovery_key_once: "Nobody can show this key to you again.", "Nobody can show this key to you again.";
    recovery_making: "Making your recovery key", "Je herstelsleutel wordt gemaakt";
    recovery_copy: "Type your recovery key", "Typ je herstelsleutel over";
    recovery_copy_why: "Type it from your paper. Then you know that you can read it later.", "Typ hem over van je papier. Dan weet je dat je hem later kunt lezen.";
    recovery_wrong_prefix: "Group ", "Groep ";
    recovery_wrong_suffix: " is not right yet. Compare it with your paper.", " klopt nog niet. Vergelijk hem met je papier.";
    recovery_no_u: "The key has no letter U. It may be a V.", "In de sleutel staat geen letter U. Misschien is het een V.";
    accounts_unread: "The accounts on this computer could not be read.", "De accounts op deze computer konden niet worden gelezen.";
    read_again: "Read again", "Opnieuw lezen";
    sheets_empty: "Open a .csv file from Files.", "Open een .csv-bestand vanuit Bestanden.";
    sheets_no_table: "Not a CSV table. Not opened.", "Geen CSV-tabel. Niet geopend.";
    sheets_reopen: "Open it again from Files.", "Open het opnieuw vanuit Bestanden.";
    sheets_keep: "Keep my text open", "Mijn tekst open houden";
    sheets_error: "#ERROR", "#FOUT";
    sheets_refused: "Refused", "Geweigerd";
    sheets_header_in_use: "delete the data rows first", "verwijder eerst de rijen";
    sheets_not_a_number: "not a number", "geen getal";
    sheets_number_too_large: "number too large", "getal te groot";
    sheets_row_limit: "row limit reached", "te veel rijen";
    sheets_column_limit: "column limit reached", "te veel kolommen";
    sheets_cell_too_long: "cell text too long", "tekst in de cel te lang";
    sheets_text_limit: "table text limit reached", "tabel heeft te veel tekst";
    sheets_last_column: "the last column stays", "de laatste kolom blijft";
    sheets_too_wide: "number too wide for the cell", "getal te breed voor de cel";
    sheets_out_of_memory: "out of memory", "onvoldoende geheugen";
    sheets_no_undo: "This change cannot be undone.", "Dit kan niet ongedaan worden gemaakt.";
    sheets_not_allowed: "not allowed", "niet toegestaan";
    sheets_insert_row: "Insert row", "Rij invoegen";
    sheets_insert_column: "Insert column", "Kolom invoegen";
    sheets_delete_row: "Delete row", "Rij verwijderen";
    sheets_delete_column: "Delete column", "Kolom verwijderen";
    sheets_read_new: "Discard and read new version", "Verwerpen en nieuwe lezen";
    sheets_add_row: "Empty table. Insert adds a row.", "Lege tabel. Insert voegt een rij toe.";
    ins_gone: "Installing cannot go on", "Het installeren kan niet doorgaan";
    ins_gone_what: "The part of the system that installs has stopped.", "Het deel van het systeem dat installeert is gestopt.";
    ins_none_written: "Nothing was written to a drive.", "Er is op geen enkele schijf iets geschreven.";
    calculator_expression: "Expression", "Berekening";
    calculator_history_empty: "No calculations yet", "Nog niets berekend";
    calculator_history_session: "Results stay in this session.", "Resultaten blijven in deze sessie.";
    calculator_history_clear: "Clear history", "Geschiedenis wissen";
    photos_denied: "Access to this image was denied.", "Toegang tot deze afbeelding is geweigerd.";
    photos_revoked: "Access to this image was revoked.", "Toegang tot de afbeelding is ingetrokken.";
    photos_changed: "The selected version has changed. Reopen the image.", "De gekozen versie is gewijzigd. Open de afbeelding opnieuw.";
    photos_read_failed: "Could not read the image.", "De afbeelding kon niet worden gelezen.";
    photos_too_large: "The image exceeds the memory limit.", "De afbeelding overschrijdt de geheugenlimiet.";
    photos_damaged: "The image is damaged.", "De afbeelding is beschadigd.";
    photos_unsupported: "This image format is not supported.", "Dit afbeeldingsformaat wordt niet ondersteund.";
    photos_memory: "Not enough memory to open the image.", "Onvoldoende geheugen om de afbeelding te openen.";
    photos_cancelled: "Opening cancelled.", "Openen geannuleerd.";
    photos_failed: "Could not process the image.", "De afbeelding kon niet worden verwerkt.";
    photos_empty: "No image open.", "Geen afbeelding geopend.";
    photos_opening: "Opening image.", "Afbeelding openen.";
    photos_opened: "Image opened.", "Afbeelding geopend.";
    photos_closed: "Image viewer closed.", "Afbeeldingsviewer gesloten.";
    downloads_title: "Download portal", "Downloadportaal";
    downloads_label: "Download portal, not a browser", "Downloadportaal, geen browser";
    downloads_not_browser: "Not a browser", "Geen browser";
    downloads_saves_only: "Saves files without opening them.", "Slaat bestanden op zonder ze te openen.";
    downloads_address: "Address (http:// only)", "Adres (alleen http://)";
    downloads_enter_address: "Enter an address and select Fetch.", "Voer een adres in en kies Ophalen.";
    downloads_fetch: "Fetch", "Ophalen";
    downloads_cancel: "Cancel", "Annuleren";
    downloads_save: "Save to Files", "Opslaan in Bestanden";
    downloads_fetching: "Fetching...", "Bezig met ophalen...";
    downloads_fetched: "File fetched without opening it.", "Opgehaald. De inhoud wordt niet geopend.";
    downloads_saving: "Saving...", "Bezig met opslaan...";
    downloads_saved: "Saved to Files.", "Opgeslagen in Bestanden.";
    downloads_url: "Invalid HTTP address.", "Ongeldig HTTP-adres.";
    downloads_https: "HTTPS is unavailable. The portal never switches to HTTP.", "HTTPS is niet beschikbaar. Het portaal schakelt nooit over op HTTP.";
    downloads_not_found: "Address not found.", "Adres niet gevonden.";
    downloads_denied: "This app has no network permission for this address.", "Deze app heeft geen netwerkrecht voor dit adres.";
    downloads_timeout: "The request timed out.", "Geen antwoord binnen de tijd.";
    downloads_malformed: "The server sent an invalid response.", "Het antwoord van de server is ongeldig.";
    downloads_too_large: "The file exceeds 63 KiB.", "Het bestand is groter dan 63 KiB.";
    downloads_quota: "Not enough space in Files.", "Te weinig ruimte in Bestanden.";
    downloads_truncated: "The connection closed before the file arrived in full.", "De verbinding werd verbroken voordat het bestand volledig binnen was.";
    downloads_redirect: "The portal did not follow the redirect.", "Het portaal heeft de doorverwijzing niet gevolgd.";
    downloads_refused: "The server refused to send the file.", "De server weigerde het bestand te sturen.";
    downloads_network: "Network error.", "Netwerkfout.";
    downloads_cancelled: "Cancelled.", "Geannuleerd.";
    downloads_save_unavailable: "Saving to Files is unavailable here.", "Opslaan in Bestanden is hier niet beschikbaar.";
    downloads_save_failed: "Save failed.", "Opslaan mislukt.";
    downloads_bytes: "Size in bytes: ", "Grootte in bytes: ";
    downloads_status: "HTTP status: ", "HTTP-status: ";
    downloads_waiting: "Waiting for confirmation", "Wacht op de bevestiging";
    downloads_keys: "Enter to select · Esc to go back", "Enter kiezen · Esc terug";
    help_title: "Help and diagnostics", "Hulp en diagnose";
    help_tab_help: "Help", "Hulp";
    help_tab_diagnostics: "Diagnostics", "Diagnose";
    help_severity_debug: "Debug", "Detail";
    help_severity_info: "Info", "Info";
    help_severity_warning: "Warning", "Waarschuwing";
    help_severity_error: "Error", "Fout";
    help_severity_critical: "Critical", "Kritiek";
    help_means_debug: "Technical detail", "Technisch detail";
    help_means_info: "Normal event", "Normale gebeurtenis";
    help_means_warning: "Needs attention", "Vraagt aandacht";
    help_means_error: "Operation failed", "Bewerking mislukt";
    help_means_critical: "Component stopped", "Onderdeel gestopt";
    help_area_kernel: "Kernel", "Kernel";
    help_area_processes: "Processes", "Processen";
    help_area_permissions: "Permissions", "Rechten";
    help_area_storage: "Storage", "Opslag";
    help_area_network: "Network", "Netwerk";
    help_area_runtime: "Runtime", "Uitvoering";
    help_area_security: "Security", "Beveiliging";
    help_area_updates: "Updates", "Updates";
    help_system_information: "System information", "Systeemgegevens";
    help_choose_topic: "Choose a topic", "Kies een onderwerp";
    help_offline: "Offline help", "Hulp, offline";
    help_no_source: "No diagnostic source granted", "Geen diagnosebron toegekend";
    help_no_source_log: "This app has no access to the system log.", "Deze app heeft geen toegang tot het systeemlogboek gekregen.";
    help_no_source_status: "No system status is shown here.", "Hier wordt geen systeemstatus getoond.";
    help_no_source_help: "Help still works offline.", "Hulp blijft offline werken.";
    help_denied: "Diagnostics denied", "Diagnose geweigerd";
    help_denied_request: "The system denied this request.", "Het systeem weigerde deze aanvraag.";
    help_denied_details: "Only administrators can see private details.", "Alleen beheerders kunnen privacygevoelige details zien.";
    help_no_messages: "No messages", "Geen meldingen";
    help_no_messages_text: "There are no messages.", "Er zijn geen meldingen.";
    help_messages: "Messages", "Meldingen";
    help_redacted_messages: "Redacted messages", "Afgeschermde meldingen";
    help_redacted: "Redacted. Details were omitted.", "Afgeschermd: details zijn weggelaten.";
    help_redacted_short: "Details hidden", "Details afgeschermd";
    help_overwritten: "Redacted. Older messages were overwritten.", "Afgeschermd; oudere meldingen zijn al overschreven.";
    help_overwritten_short: "Older messages overwritten", "Oudere meldingen overschreven";
    help_details_omitted: "details omitted", "details weggelaten";
    help_no_details: "no details", "geen details";
    help_work_area: "Work area", "Werkvlak";
    help_window: "Window", "Venster";
    help_scale: "Scale", "Schaal";
    help_kernel_abi: "Kernel ABI", "Kernel-ABI";
    help_unknown: "Unknown", "Onbekend";
    help_back: "Back (Esc)", "Terug (Esc)";
    help_hint_open: "Enter opens", "Enter opent";
    help_hint_scroll: "Arrows to scroll", "Blader met pijltjes";
    help_hint_back: "Esc goes back", "Esc terug";
    help_hint_diagnostics: "Tab System · F1 Help", "Tab Systeem · F1 Hulp";
    help_hint_system: "Tab Help", "Tab Hulp";
    help_hint_system_scroll: "Tab Help · Arrows to scroll", "Tab Hulp · Blader met pijltjes";
    help_welcome: "Welcome to Baryon OS", "Welkom bij Baryon OS";
    help_welcome_about: "Find help here and check diagnostic messages.", "Vind hier hulp en bekijk diagnosemeldingen.";
    help_welcome_offline: "Help is stored on this device and works without an internet connection.", "Alle hulpteksten staan op dit apparaat. Je hebt geen internetverbinding nodig om ze te lezen.";
    help_welcome_choose: "Choose a topic with the arrow keys and press Enter to open it. Press Esc to return to the list. Press Tab to move to the next tab.", "Kies een onderwerp met de pijltoetsen en druk op Enter om het te openen. Met Esc ga je terug naar de lijst. Met Tab ga je naar het volgende tabblad.";
    help_keys: "Windows and keys", "Vensters en toetsen";
    help_keys_super: "Super is the key with the logo.", "Super is de toets met het logo.";
    help_keys_desktop: "Press Super+D to show the desktop. Press again to restore windows.", "Druk op Super+D voor het bureaublad. Druk nogmaals om de vensters te herstellen.";
    help_keys_files: "Super+E focuses Files.", "Super+E gaat naar Bestanden.";
    help_keys_settings: "Super+I opens Settings.", "Super+I opent Instellingen.";
    help_keys_cover: "Super+L covers the screen. This does not secure an account.", "Super+L schermt het scherm af. Dit beveiligt geen account.";
    help_keys_focus: "Press F6 to move focus to the next window. Only the focused window receives keystrokes.", "Met F6 verplaats je de focus naar het volgende venster. Toetsen gaan alleen naar het venster dat de focus heeft.";
    help_keys_app: "In this app:", "In deze app:";
    help_keys_arrows: "  Up and Down arrows: choose topic or line", "  Pijl omhoog en omlaag: onderwerp of regel kiezen";
    help_keys_page: "  Page Up and Page Down: a screen back or ahead", "  Page Up en Page Down: een scherm terug of verder";
    help_keys_enter: "  Enter or space: open topic", "  Enter of spatie: onderwerp openen";
    help_keys_esc: "  Esc: back to the list", "  Esc: terug naar de lijst";
    help_keys_tab: "  Tab: Help, Diagnostics and System", "  Tab: Hulp, Diagnose en Systeem";
    help_keys_shift_tab: "  Shift+Tab: previous tab", "  Shift+Tab: vorig tabblad";
    help_keys_system: "System shows the dimensions of the work area and this window in pixels, plus the scale. The kernel ABI is the version of the interface that the app uses to communicate with the kernel.", "Systeem toont de afmetingen van het werkvlak en dit venster in pixels, plus de schaal. Kernel-ABI is de versie van de interface waarmee de app met de kernel communiceert.";
    help_privacy: "Permissions and privacy", "Rechten en privacy";
    help_privacy_granted: "An app only gets the permissions you grant it. Installing an app gives it no access to your files, the network or admin features.", "Een app krijgt alleen de rechten die je toekent. Installeren geeft een app geen toegang tot je bestanden, het netwerk of beheerfuncties.";
    help_privacy_self: "This app itself has no access to your files, the network or devices. The app sees diagnostic information only if the system assigns it a redacted diagnostic source.", "Deze app heeft zelf geen toegang tot je bestanden, het netwerk of apparaten. Diagnose-informatie ziet de app alleen als het systeem een afgeschermde diagnosebron toekent.";
    help_reading: "Reading diagnostics", "Diagnose lezen";
    help_reading_source: "The Diagnostics tab shows messages from the system log, if that source has been assigned.", "Het tabblad Diagnose toont meldingen uit het systeemlogboek, als die bron is toegekend.";
    help_reading_severity: "Severity of a message:", "Ernst van een melding:";
    help_reading_info: "  Info: normal event", "  Info: normale gebeurtenis";
    help_reading_warning: "  Warning: something needs attention", "  Waarschuwing: iets vraagt aandacht";
    help_reading_error: "  Error: an operation failed", "  Fout: een bewerking is mislukt";
    help_reading_critical: "  Critical: a component has stopped", "  Kritiek: een onderdeel is gestopt";
    help_reading_redacted: "Redacted means privacy-sensitive details, such as process and program data, are hidden.", "Afgeschermd betekent dat privacygevoelige details, zoals proces- en programmagegevens, zijn weggelaten.";
    help_reading_older: "Older messages may have been overwritten; the app says so when that happens.", "Oudere meldingen kunnen al zijn overschreven; de app zegt het als dat zo is.";
    help_report: "Reporting a problem", "Een probleem melden";
    help_report_describe: "Describe what you did and what you expected.", "Beschrijf wat je deed en wat je verwachtte.";
    help_report_export: "A diagnostics export contains only the redacted messages: no process identity, program hash or error context.", "Een export van de diagnose bevat alleen de afgeschermde meldingen: geen procesidentiteit, programma-hash of foutcontext.";
    help_report_file: "You cannot save an export to a file yet.", "Je kunt een export nog niet in een bestand opslaan.";
    language_name: "English", "Nederlands";
    settings_apps: "Apps", "Apps";
    settings_updates: "Updates", "Updates";
}

/// The words of the current language. Read them again for every frame.
pub struct Current;
pub static UI: Current = Current;
/// Every language of this image.
pub static LANGUAGES: [&Labels; 2] = [&ENGLISH, &DUTCH];
/// The language of the image, until someone chooses another one.
const OWN: usize = cfg!(feature = "locale-nl") as usize;
static LANGUAGE: AtomicUsize = AtomicUsize::new(OWN);
/// The language file, and the languages of it that have been used. Their numbers follow
/// those of `LANGUAGES`.
static FILE: FillOnce<(Resource<'static>, &'static Read)> = FillOnce::new();
type Read = [FillOnce<Labels>; 22];

/// Offer the languages of the language file from now on. On a fault, and without a
/// file, there are the languages of the image only.
pub fn open_languages(file: &'static [u8]) -> Result<(), Fault> {
    // Named only here, so that a program without the file has no room for its languages.
    static READ: Read = [const { FillOnce::new() }; 22];
    FILE.set((Resource::parse(file)?, &READ));
    Ok(())
}

/// Choose the language of every later frame, and its letters. Without a choice, or
/// with a language that is missing or damaged, that is the language of the image.
/// True when the words are now other ones: then draw everything again.
pub fn set_language(tag: Option<&str>) -> bool {
    let own = |tag| LANGUAGES.iter().position(|l| l.language_tag == tag);
    let index = match tag.map(|tag| own(tag).ok_or(tag)) {
        Some(Err(tag)) => from_file(tag),
        built_in => {
            super::draw_built_in();
            built_in.and_then(Result::ok)
        }
    };
    let index = index.unwrap_or(OWN);
    LANGUAGE.swap(index, Ordering::Relaxed) != index
}

/// The number of a language of the file, after its letters are in use.
fn from_file(tag: &str) -> Option<usize> {
    let read = || {
        let (file, languages) = FILE.get()?;
        let words = file.words(tag, Labels::LIST).ok()?;
        let known = |place: &FillOnce<Labels>| place.get().is_some_and(|l| l.language_tag == tag);
        let at = languages.iter().position(known).or_else(|| {
            let labels = Labels::read(&words)?;
            languages.iter().position(|place| place.set(labels))
        })?;
        super::draw_letters(file, words.letters()).ok()?;
        Some(LANGUAGES.len() + at)
    };
    let index = read();
    if index.is_none() {
        super::draw_built_in();
    }
    index
}

/// The tags that can be chosen: those of the image and then those of the file.
pub fn languages() -> impl Iterator<Item = &'static str> {
    let built_in = LANGUAGES.iter().map(|labels| labels.language_tag);
    let file = FILE
        .get()
        .into_iter()
        .flat_map(|(file, _)| file.languages());
    built_in.chain(file.filter(|tag| LANGUAGES.iter().all(|l| l.language_tag != *tag)))
}

/// The tag after the current one, for a control that steps through them.
pub fn next_language() -> &'static str {
    let later = languages().skip_while(|tag| *tag != UI.language_tag).nth(1);
    later.unwrap_or(LANGUAGES[0].language_tag)
}

/// The words of the next language of the image. English follows a language of the file.
pub fn following(labels: &Labels) -> &'static Labels {
    let at = LANGUAGES
        .iter()
        .position(|l| l.language_tag == labels.language_tag);
    LANGUAGES[at.map_or(0, |at| at + 1) % LANGUAGES.len()]
}

impl core::ops::Deref for Current {
    type Target = Labels;
    /// Not inlined: that would repeat it at every text.
    #[inline(never)]
    fn deref(&self) -> &Labels {
        let index = LANGUAGE.load(Ordering::Relaxed);
        let read = || FILE.get()?.1.get(index - LANGUAGES.len())?.get();
        match LANGUAGES.get(index) {
            Some(labels) => labels,
            None => read().unwrap_or(LANGUAGES[OWN]),
        }
    }
}

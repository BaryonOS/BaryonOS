//! English is the default. Each supported locale supplies every key at compile time.
//! Internal API names, search aliases, user content and stored file names are not translated.
use core::sync::atomic::{AtomicUsize, Ordering};
macro_rules! catalog {
    ($($key:ident: $en:literal, $nl:literal;)*) => {
        pub struct Labels { $(pub $key: &'static str,)* }
        pub const ENGLISH: Labels = Labels { $($key:$en,)* };
        pub const DUTCH: Labels = Labels { $($key:$nl,)* };
    }
}

// Keep the public catalogue constructible with its existing fields.
impl Labels {
    pub fn power(&self) -> &'static str {
        match self.language_tag {
            "nl" => "Aan/uit",
            _ => "Power",
        }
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
    select_hint: "Select result · Ctrl+R", "Klik resultaat of Ctrl+R: selecteren";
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
    clipboard_unavailable: "Copy or paste failed. Try again.", "Probeer opnieuw te kopiëren of plakken.";
    language_tag: "en", "nl";
    esc_back: "Back · Esc", "Esc terug";
    search_compact: "Name/content", "Naam/inhoud";
    fs_readonly_device: "Read-only on this device.", "Alleen lezen op dit apparaat.";
    fs_document_opened: "Document opened.", "Document geopend.";
    fs_unsaved_changes: "Unsaved changes.", "Wijzigingen nog niet opgeslagen.";
    fs_saving: "Saving…", "Opslaan…";
    fs_saved_device: "Saved to this device.", "Op dit apparaat opgeslagen.";
    fs_renamed_pending_save: "Renamed. Save to keep the change.", "Naam gewijzigd. Bewaar om de wijziging vast te leggen.";
    fs_restored_revision: "Earlier content saved as a new revision.", "Eerdere inhoud als nieuwe revisie bewaard.";
    fs_restore_refresh_failed: "Restore saved, but reload failed. Do not edit this old view.", "Herstel bewaard; opnieuw lezen mislukt. Bewerk deze oude weergave niet.";
    fs_needs_save: "Save your changes first, or keep editing.", "Bewaar eerst je wijzigingen of ga verder met bewerken.";
    fs_preview_unavailable: "No full text preview. Nothing was restored.", "Geen volledige tekstpreview beschikbaar; er is niets hersteld.";
    fs_search_names_only: "Content search failed. Only names were checked.", "Inhoud kon niet worden doorzocht; alleen namen zijn gecontroleerd.";
    fs_cancelled: "Save cancelled. Your text stays open.", "Opslaan geannuleerd. Je tekst blijft open.";
    fs_input_lost: "Input lost. Your text stays open.", "Invoer onderbroken. Je tekst blijft open.";
    fs_clipboard_too_long: "This selection does not fit the clipboard yet.", "Deze selectie past nog niet op het klembord.";
    fs_clipboard_unavailable: "Copy or paste interrupted. Try again.", "Kopiëren of plakken onderbroken. Probeer opnieuw.";
    fs_protected_project: "Files cannot open or restore this project yet.", "Bestanden kan dit project nog niet openen of terugzetten.";
    fs_protected: "Protected files", "Beveiligde bestanden";
    fs_protected_title: "Protected", "Beveiligd";
    fs_damaged_not_searched: "A damaged file was not searched.", "Een beschadigd bestand is niet doorzocht.";
    fs_answer_question: "Answer the question on the screen.", "Beantwoord de vraag op het scherm.";
    fs_not_allowed: "Not allowed. Nothing changed.", "Niet toegestaan. Er is niets gewijzigd.";
    fs_ask_later: "Asked too often. Try again in a few minutes.", "Te vaak gevraagd. Probeer het over een paar minuten opnieuw.";
    fs_protected_unavailable: "Protected files are unavailable. Other files still work.", "Beveiligde bestanden zijn niet beschikbaar. Andere bestanden werken nog.";
    fs_protected_read_only: "This device cannot save protected files yet. Text stays open.", "Dit apparaat kan nog geen beveiligde bestanden bewaren. Tekst blijft open.";
    fs_protected_full: "No room for a protected file. Empty its Recently deleted.", "Geen plaats voor een beveiligd bestand. Leeg Recent verwijderd.";
    fs_protected_damaged: "This protected file is damaged. It was not opened.", "Dit beveiligde bestand is beschadigd. Het is niet geopend.";
    fs_name_too_long: "This name is too long.", "Deze naam is te lang.";
    fs_invalid_utf8: "This file is not valid UTF-8 text.", "Dit bestand is geen geldige UTF-8-tekst.";
    fs_no_free_object: "No space for a new document.", "Er is geen ruimte voor een nieuw document.";
    fs_readonly_change_denied: "Read-only. Changes are not allowed.", "Alleen lezen: wijzigen is niet toegestaan.";
    fs_content_too_large: "Text does not fit in available space.", "Tekst past niet in de beschikbare ruimte.";
    fs_conflict: "There is a new version. Your text stays open.", "Er is een nieuwe versie. Je tekst blijft open.";
    fs_storage_uncertain: "Save uncertain. Text stays open.", "Opslag onzeker. Je tekst blijft open.";
    fs_storage_closed: "Storage connection lost. Text stays open.", "Opslagverbinding verbroken. Tekst blijft open.";
    fs_busy: "Saving. Text stays open.", "Opslaan loopt al. Je tekst blijft open.";
    fs_access_denied: "No permission for this document. Nothing changed.", "Geen toestemming voor dit document. Er is niets gewijzigd.";
    fs_foreign_device: "This disk already holds other data. Nothing changed.", "Deze schijf bevat al andere gegevens. Er is niets gewijzigd.";
    fs_full: "Storage full. Not saved. Your text stays open.", "Opslagruimte vol. Niet opgeslagen. Je tekst blijft open.";
    fs_quota: "Your quota is full. Nothing saved. Your text stays open.", "Je opslagruimte is opgebruikt. Niet opgeslagen. Je tekst blijft open.";
    fs_io_failed: "Read or save failed. Nothing confirmed.", "Lezen of opslaan mislukt. Er is niets bevestigd.";
    fs_failed: "Action failed. Your text stays open.", "Handeling mislukt. Je tekst blijft open.";
    fs_restored_compact: "Restored as a new revision.", "Hersteld als nieuwe revisie.";
    fs_restore_refresh_failed_compact: "Restored. Reopen before editing.", "Hersteld; heropen voor je bewerkt.";
    fs_renamed_pending_save_compact: "Renamed. Save to keep it.", "Naam gewijzigd; nog bewaren.";
    fs_needs_save_compact: "Save first, or keep editing.", "Bewaar eerst, of bewerk verder.";
    fs_assignment_failed_compact: "Not moved. Reopen and organize.", "Niet verplaatst; heropen en orden.";
    fs_preview_unavailable_compact: "No preview. Nothing restored.", "Geen preview; niets hersteld.";
    fs_search_names_only_compact: "Content search failed. Retry.", "Inhoud zoeken mislukt; herhaal.";
    fs_cancelled_compact: "Save stopped. Text stays open.", "Opslaan gestopt. Tekst blijft open.";
    fs_input_lost_compact: "Input lost. Text open.", "Invoer onderbroken; tekst open.";
    fs_clipboard_too_long_compact: "Selection too large for clipboard.", "Selectie te groot voor klembord.";
    fs_clipboard_unavailable_compact: "Clipboard error. Try again.", "Klembordfout. Probeer opnieuw.";
    fs_protected_project_compact: "Project not supported yet.", "Project nog niet ondersteund.";
    fs_damaged_not_searched_compact: "A damaged file was not searched.", "Beschadigd bestand niet doorzocht.";
    fs_protected_unavailable_compact: "Protected files unavailable.", "Beveiligd: niet beschikbaar.";
    fs_protected_read_only_compact: "Cannot save protected files yet.", "Beveiligd bewaren kan nog niet.";
    fs_protected_full_compact: "Full. Empty Recently deleted.", "Vol. Leeg Recent verwijderd.";
    fs_protected_damaged_compact: "Damaged. File not opened.", "Beschadigd. Niet geopend.";
    fs_ask_later_compact: "Asked too often. Try again later.", "Te vaak gevraagd. Probeer later.";
    fs_invalid_utf8_compact: "Not valid UTF-8 text.", "Geen geldige UTF-8-tekst.";
    fs_no_free_object_compact: "No space for new document.", "Geen ruimte voor nieuw document.";
    fs_readonly_change_denied_compact: "Read-only. Cannot change.", "Alleen lezen: wijzigen kan niet.";
    fs_content_too_large_compact: "Text does not fit in space.", "Tekst past niet in de ruimte.";
    fs_conflict_compact: "New version. Your text stays open.", "Nieuwe versie. Je tekst blijft open.";
    fs_storage_closed_compact: "Storage disconnected. Text open.", "Opslag verbroken. Tekst blijft open.";
    fs_full_compact: "Storage full. Text not saved.", "Opslag vol. Tekst niet bewaard.";
    fs_quota_compact: "Quota reached. Text not saved.", "Je ruimte is op. Tekst niet bewaard.";
    fs_io_failed_compact: "I/O error. Nothing confirmed.", "Lees- of opslagfout. Niets bevestigd.";
    fs_access_denied_compact: "No permission. Nothing changed.", "Geen toestemming. Niets gewijzigd.";
    fs_foreign_device_compact: "Disk not empty. Nothing changed.", "Schijf niet leeg. Niets gewijzigd.";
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
    editor_export: "Export", "Exporteren";
    editor_export_hint: "Export unprotected copy · Ctrl+G", "Onbeveiligde kopie exporteren · Ctrl+G";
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
    editor_close_app: "Close app", "Programma sluiten";
    editor_save_or_discard: "Save or discard your changes.", "Bewaar of verwerp je wijzigingen.";
    editor_save_or_return: "Save your changes or go back.", "Bewaar je wijzigingen of ga terug.";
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
    fs_deleted_help: "Enter restores. Shift+Delete asks to erase.", "Enter zet terug. Shift+Delete vraagt om bevestiging.";
    fs_purge_title: "Delete permanently?", "Definitief verwijderen?";
    fs_purge_warning: "Removes all versions. Traces can stay on disk.", "Verwijdert alle versies. Sporen kunnen blijven.";
    fs_refresh: "Refresh", "Vernieuwen";
    fs_previous: "Previous files", "Vorige bestanden";
    fs_next: "Next files", "Volgende bestanden";
    editor_previous: "Previous version", "Vorige versie";
    editor_earlier: "Earlier version", "Eerdere versie";
    editor_content: "Earlier content", "Eerdere inhoud";
    editor_all: "All documents", "Alle documenten";
    editor_return: "Back without changes", "Terug zonder wijzigen";
    editor_restore: "Restore as new version", "Herstel als nieuwe versie";
    editor_apply_name: "Apply name", "Naam toepassen";
    editor_apply: "Apply", "Toepassen";
    editor_rename_title: "Name your document", "Een naam voor je document";
    editor_rename_help: "The name is saved with the text.", "De naam wordt samen met je tekst bewaard.";
    editor_versions: "Version history", "Versiegeschiedenis";
    editor_restore_help: "Restoring saves the earlier text as a new revision.", "Herstellen bewaart eerdere inhoud als een nieuwe revisie.";
    editor_no_preview: "Full preview unavailable. Nothing was restored.", "Geen volledige tekstpreview beschikbaar. Er is niets hersteld.";
    editor_lines: "Lines", "Regels";
    editor_of: "of", "van";
    editor_truncated: "Partial preview", "Verkorte preview";
    search_files: "Search by name or content", "Zoek op naam en inhoud";
    search_hint: "Search by name or content · Ctrl+F", "Zoek op naam en inhoud · Ctrl+F";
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
    save_project: "Save in project", "Bewaar in project";
    saved_project: "Document saved in the project.", "Document opgeslagen in het project.";
    assignment_failed: "Project saved. Document unchanged. Reopen it before trying again.", "Project bewaard. Document ongewijzigd. Open het opnieuw en probeer het nog eens.";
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
    no_app_found: "No app found", "Geen programma gevonden";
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
    arrange_windows: "Arrange windows", "Ordenen";
    show_windows: "Show all windows", "Alles tonen";
    focus_window: "Focus this window", "Dit werk";
    close_window: "Close · Alt+F4", "Sluiten · Alt+F4";
    move_window: "Move · Alt+F7", "Alt+F7 · Verplaatsen";
    resume_work: "OPEN WINDOWS", "OPEN VENSTERS";
    find_window: "Search open windows", "Zoek in open vensters";
    no_matching_window: "No matching windows", "Geen open werk met deze naam";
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
    wrong_password: "Incorrect password", "Onjuist wachtwoord";
    sign_in_timeout: "That took too long. Try again.", "Het duurde te lang. Probeer het opnieuw.";
    enter_password: "Enter your password.", "Voer je wachtwoord in.";
    method_unavailable: "Unavailable. Your session stays locked.", "Niet beschikbaar. Je sessie blijft vergrendeld.";
    retry_prefix: "Too many attempts. Try again in ", "Te veel pogingen. Probeer het over ";
    retry_suffix: " s.", " s opnieuw.";
    device_storage: "Storage: on this device", "Opslag: op dit apparaat";
    language_input: "Language: English · keyboard and mouse", "Taal: Nederlands · toetsenbord en muis";
    setup_language: "Language and input", "Taal en bediening";
    profile_name: "Profile name", "Profielnaam";
    setup_storage: "Storage", "Opslag";
    summary: "Summary", "Samenvatting";
    create_here: "Create a local profile on this device.", "Maak een lokaal profiel op dit apparaat.";
    single_language: "Change the language later in Settings.", "Wijzig de taal later in Instellingen.";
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
    move_hint_short: "Move · Enter to keep · Esc to cancel", "Verplaatsen · Enter · Esc";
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
    dark: "Settings · Dark", "Instellingen · Donker";
    light: "Settings · Light", "Instellingen · Licht";
    contrast: "Settings · High contrast", "Instellingen · Hoog contrast";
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
    choose_category: "Choose a category or change the search.", "Kies een gevonden categorie of pas je zoekopdracht aan.";
    session_controls: "Controls for this session.", "Bediening van de huidige sessie.";
    display_scope: "Light and high contrast apply to the desktop and supported apps.", "Licht en hoog contrast gelden voor het bureaublad en ondersteunde apps.";
    apps_scope: "Apps included in this boot image.", "Apps in de huidige opstartimage.";
    profile_scope: "Only the account service can open profiles.", "Een profiel wordt alleen via de accountdienst geopend.";
    storage_scope: "Open your documents in Files.", "Open je documenten in Bestanden.";
    input_scope: "English · Keyboard and mouse", "Nederlands · Toetsenbord en muis";
    temporary: "These choices are lost after restart.", "Deze keuzes worden niet na een herstart bewaard.";
    saved: "These choices are kept after restart.", "Deze keuzes blijven na een herstart bewaard.";
    no_access: "Access information is unavailable.", "Toegangsgegevens zijn nu niet beschikbaar.";
    identity: "Baryon OS · Orbital v2 · Native Rust", "Baryon OS · Orbital v2 · Native Rust";
    no_settings: "These settings are unavailable.", "Deze instellingen zijn nu niet beschikbaar.";
    unsaved: "Not saved after restart.", "Niet opgeslagen na opnieuw opstarten.";
    no_results: "No settings found.", "Geen instellingen gevonden.";
    language: "Language · English", "Taal · Nederlands";
    input: "Keyboard and mouse", "Toetsenbord en muis";
    guest_warning: "VM preview · Screen controls do not secure an account", "VM-preview · schermbediening is geen accountbeveiliging";
}

// Keep additional controls source compatible with public Labels literals.
macro_rules! keyboard_labels {
    ($($key:ident: $en:literal, $nl:literal;)*) => {
        impl Labels {
            $(pub fn $key(&self) -> &'static str {
                match self.language_tag { "nl" => $nl, _ => $en }
            })*
        }
    }
}

keyboard_labels! {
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
    ask_restore: "Restore an older version?", "Oudere versie terugzetten?";
    ask_recover: "Recover a damaged file?", "Beschadigd bestand herstellen?";
    ask_export: "Export without protection?", "Exporteren zonder beveiliging?";
    ask_detail: "Files asks for your permission, for this one action.", "Bestanden vraagt je toestemming, voor deze ene handeling.";
    ask_unverified: "Protected file · name not verified", "Beveiligd bestand · naam niet vastgesteld";
    ask_restore_effect: "The current version stays available as an older one.", "De huidige versie blijft beschikbaar als oudere versie.";
    ask_recover_effect: "The newest version cannot be read.", "De nieuwste versie is niet te lezen.";
    ask_export_effect: "Anyone who gets the copy can read it.", "Iedereen die de kopie krijgt, kan die lezen.";
    ask_export_original: "The protected file does not change.", "Het beveiligde bestand verandert niet.";
    ask_allow_restore: "Restore this version", "Deze versie terugzetten";
    ask_allow_recover: "Recover this version", "Deze versie herstellen";
    ask_allow_export: "Export without protection", "Exporteren zonder beveiliging";
}

/// The words of the current language. Read them again for every frame.
pub struct Current;
pub static UI: Current = Current;
static LANGUAGES: [&Labels; 2] = [&ENGLISH, &DUTCH];
/// The language of the image, until someone chooses another one.
const OWN: usize = cfg!(feature = "locale-nl") as usize;
static LANGUAGE: AtomicUsize = AtomicUsize::new(OWN);

/// Choose the language of every later frame. Without a choice, or with a
/// language this image does not have, that is the language of the image.
/// True when the words are now other ones: then draw everything again.
pub fn set_language(tag: Option<&str>) -> bool {
    let index = LANGUAGES.iter().position(|l| Some(l.language_tag) == tag);
    let index = index.unwrap_or(OWN);
    LANGUAGE.swap(index, Ordering::Relaxed) != index
}

/// The tag after the current one, for a control that steps through them.
pub fn next_language() -> &'static str {
    LANGUAGES[(LANGUAGE.load(Ordering::Relaxed) + 1) % LANGUAGES.len()].language_tag
}

impl core::ops::Deref for Current {
    type Target = Labels;
    fn deref(&self) -> &Labels {
        LANGUAGES[LANGUAGE.load(Ordering::Relaxed)]
    }
}

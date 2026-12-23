# Product tasks and privacy checks

The [product task register](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/PRODUCT-TASKS.md) contains 299 cases from the original comparison and 24 planned additions of 23 December 2026. The comparison separates 26 checks that reuse existing observations, 194 that refine an outcome and 79 additions. The [scope decision](https://github.com/BaryonOS/BaryonOS/blob/main/docs/decisions/ADR-PRODUCT-TASKS-20261220.md) explains which release profile applies. These numbers describe the work, not the number of delivered features.

The profile table counts the original comparison. The additions hold 9 Option and 15 Later cases. Cases 403 to 408 for network folders, a VPN, games and remote control, and cases 409 to 413 for received files and withdrawn apps, are counted separately; none is implemented.

| Profile | Cases | Example |
|---|---:|---|
| Base | 91 | **034** checks that the real suffix of a double-extension file is visible before opening. Revealing hidden names must not expand access. |
| Option | 174 | **254** checks a local reading view with headings, captions and keyboard navigation when that feature is offered. |
| Later | 34 | **359** limits a paired phone used as a touchpad to pointer input. Keyboard, clipboard and file access stay separate. |

## Look up a product case

Numbers preserve the original comparison. There are intentional gaps. Follow the section link and search for the full three-digit ID. The range identifies the first and last entries in that section.

| Area | Cases | IDs |
|---|---:|---|
| [Window management and desktop controls](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/PRODUCT-TASKS.md#window-management-and-desktop-controls) | 15 | `001`–`018` |
| [Displays and screen capture](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/PRODUCT-TASKS.md#displays-and-screen-capture) | 6 | `019`–`024` |
| [Files and search](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/PRODUCT-TASKS.md#files-and-search) | 13 | `025`–`037` |
| [Space, backup and import](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/PRODUCT-TASKS.md#space-backup-and-import) | 7 | `038`–`045` |
| [Documents, communication and local tools](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/PRODUCT-TASKS.md#documents-communication-and-local-tools) | 14 | `048`–`065` |
| [Assistive input and audio](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/PRODUCT-TASKS.md#assistive-input-and-audio) | 11 | `066`–`087` |
| [Media and connected hardware](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/PRODUCT-TASKS.md#media-and-connected-hardware) | 13 | `088`–`100` |
| [Printing, drivers and power](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/PRODUCT-TASKS.md#printing-drivers-and-power) | 13 | `101`–`115` |
| [Network access and local sharing](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/PRODUCT-TASKS.md#network-access-and-local-sharing) | 17 | `116`–`133` |
| [Companion devices](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/PRODUCT-TASKS.md#companion-devices) | 13 | `134`–`146` |
| [Accounts and privacy](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/PRODUCT-TASKS.md#accounts-and-privacy) | 10 | `148`–`159` |
| [Storage and recovery](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/PRODUCT-TASKS.md#storage-and-recovery) | 14 | `161`–`174` |
| [Maintenance and diagnostics](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/PRODUCT-TASKS.md#maintenance-and-diagnostics) | 9 | `176`–`185` |
| [Applications and managed environments](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/PRODUCT-TASKS.md#applications-and-managed-environments) | 12 | `186`–`198` |
| [Session, input and collaboration](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/PRODUCT-TASKS.md#session-input-and-collaboration) | 13 | `202`–`214` |
| [Media, gaming and power](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/PRODUCT-TASKS.md#media-gaming-and-power) | 17 | `220`–`237` |
| [Connections, browser and accounts](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/PRODUCT-TASKS.md#connections-browser-and-accounts) | 16 | `238`–`257` |
| [Interaction, printing and notifications](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/PRODUCT-TASKS.md#interaction-printing-and-notifications) | 16 | `261`–`284` |
| [Apps and shared content](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/PRODUCT-TASKS.md#apps-and-shared-content) | 11 | `286`–`297` |
| [Assistive workflows and devices](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/PRODUCT-TASKS.md#assistive-workflows-and-devices) | 10 | `298`–`310` |
| [Power, media and sharing](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/PRODUCT-TASKS.md#power-media-and-sharing) | 11 | `314`–`325` |
| [Accessible workflows and device settings](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/PRODUCT-TASKS.md#accessible-workflows-and-device-settings) | 11 | `326`–`339` |
| [Touch, pointer and file selection](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/PRODUCT-TASKS.md#touch-pointer-and-file-selection) | 16 | `344`–`367` |
| [Video, language input and advanced storage](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/PRODUCT-TASKS.md#video-language-input-and-advanced-storage) | 11 | `368`–`378` |
| [Additional desktop and shared outcomes](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/PRODUCT-TASKS.md#additional-desktop-and-shared-outcomes) | 10 | `379`–`388` |
| [Phone and tablet](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/PRODUCT-TASKS.md#phone-and-tablet) | 14 | `389`–`402` |

## A useful failure case

For **122**, mark a connection as metered while bulk transfers are waiting. Check which work pauses, whether the queue explains the delay and whether security updates remain reachable. Switch back to a suitable connection and check for duplicate work. Test interruption and recovery with the same data and permissions.

The [privacy checks](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/PRODUCT-TASKS.md#privacy-checks-for-every-case) apply during the task. Record what a second profile or a recipient could observe, what survives restart and what refusal prevents. Attach that result to the corresponding [release requirement](https://github.com/BaryonOS/BaryonOS/wiki/Release-and-acceptance). The [application tasks](https://github.com/BaryonOS/BaryonOS/wiki/Professional-applications) use lower-case codes for a different set of outcomes.

---

[Home](https://github.com/BaryonOS/BaryonOS/wiki/Home) · [Project status](https://github.com/BaryonOS/BaryonOS/wiki/Project-status-and-roadmap) · [How to read evidence](https://github.com/BaryonOS/BaryonOS/wiki/Testing-and-Evidence)

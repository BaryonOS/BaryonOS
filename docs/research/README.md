<a id="markt--en-consumentenonderzoek"></a>

# Market and consumer research

Status: **research and strategic rationale, no native implementation evidence**.

## User interfaces and user experience

[From the first PCs to 2051](ui-ux-2026-2051.pdf) (English, 36 pages, PDF)
traces changes in personal computing from 1975 to 2026. Eleven patterns
inform forecasts for 2031, 2036 and 2051. The report proposes ways to test
how people preview changes, resume work across applications and control
what others can see. These proposals carry no implementation commitment.
The [errata](ui-ux-2026-2051-errata.md) correct or qualify figures in two places.

The [shared future vision](../design/FUTURE-VISION-2026-2051.md) translates the report
into design principles and rules of behaviour for Baryon OS.

<a id="actuele-aanvulling--fase-24-2-november-2026"></a>

## Current supplement — phases 2–4, 2 November 2026

[The new research index](2026-11-02/README.md) contains platform dossiers,
a comparative needs matrix, switching barriers and OS design trends.
The original Eurobarometer question QB6.4, table, method and evidence limits
have been checked; 58% concerns digital service providers, not OS migration.
The explorations of 28 October described below remain as dated
background; the supplement records the current source checks and limitations.

[The full OS journey](2026-11-02/journey/README.md) extends phase 4 with
installation, 28 first-day tasks, transferable knowledge and proposed
installer/onboarding contracts. These are document analyses and designs,
not completed installations or new native acceptance evidence.

## Source-bound session and repository assessments

- [Session routes — English equivalent](SESSION-ROUTES-2026-11-02.en.md) preserves the 2 November reference research and proposed native service boundaries; the [Dutch source record](SESSION-ROUTES-2026-11-02.md) remains unchanged.
- [Completeness assessment — English reading guide](../audit/os-completeness/ENGLISH.md) explains the sixteen records assessed against `380111b` and their release/evidence limits.
- [Multidisciplinary assessment — English reading guide](../audits/README.md) explains the coordinating report and sixteen specialist records assessed against `beafdedf`.

These source-bound assessments retain their original observations and proposal status. Their English entrypoints do not establish current implementation, adopt a new roadmap or replace the current normative contracts and checkpoint.

## Preserved 28 October studies

This directory preserves the repository adaptation of two studies from 28 October 2026:

- market research into gaps in the desktop OS market, European alternatives, design/performance trends, positioning and sustained switching;
- consumer research into adoption, habit, switching friction, information management, privacy, visual experience, notifications and local AI.

The full reports remain preserved as separate research artifacts. This repository document summarizes the findings for use in product and development work without silently turning research proposals into product requirements.

<a id="relatie-tot-bestaande-projectbesluiten"></a>

## Relationship to existing project decisions

The studies **confirm or support** several existing choices:

- Materiaal as the object/document-centered product direction;
- privacy and ease of use as a joint acceptance condition;
- local AI without cloud fallback;
- local or end-to-end encrypted personal storage;
- explicit, bounded app permissions;
- European control as a product orientation;
- a polished, high-quality interface rather than a privacy product that lags technically or visually.

These points were therefore not new on 28 October 2026.

<a id="wat-de-onderzoeken-wél-nieuw-toevoegen"></a>

## What the studies add

The main additions to the repository are external support and market interpretation:

1. current desktop market shares and European attitudes toward digital dependence;
2. evidence that dissatisfaction with an existing OS does not automatically lead to switching;
3. a comparison of European alternatives and lessons from their limited scale;
4. switching, compatibility, hardware validation, recovery and support as product components;
5. scientific support for habit, switching costs, first impressions, personal information management, privacy choices and continued use;
6. measurable hypotheses for performance and continued use;
7. a research route from task interviews through usability tests to a 90-/180-day pilot.

<a id="niet-automatisch-bindend"></a>

## Not automatically binding

The following proposals remain hypotheses until confirmed by user research, technical measurement or an explicit project decision:

- the precise initial target audience;
- color palettes and visual variants;
- latency, wake and search targets;
- sample sizes;
- a retention threshold such as 75%;
- sales through specific hardware or service partners;
- pricing and revenue models.

If such a hypothesis is adopted as a product requirement, record that change separately in `DECISIONS.md`, `DESIGN-AMBITION.md` or the relevant implementation specification.

<a id="actuele-bewijsgrens"></a>

## Current evidence limit

The studies describe a market and product direction. The actual technical state is always governed by [PROJECT-STATE.md](../PROJECT-STATE.md), [PROGRESS.md](../PROGRESS.md) and the source-bound verification files.

See [MARKET-AND-ADOPTION-2026-10-28.md](MARKET-AND-ADOPTION-2026-10-28.md) for the combined synthesis and sources.

See also [CONSUMER-VALUE-2026-10-28.md](CONSUMER-VALUE-2026-10-28.md) for the deeper consumer value analysis, the distinction between product and system evidence, and the concrete DV-01 scenario covering retrieval, two tools, recovery and revoked access.

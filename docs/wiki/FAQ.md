# FAQ

## Is it Linux?

No. The project develops its own kernel; see [the project scope](https://github.com/BaryonOS/BaryonOS/blob/main/README.md). Using a Linux development host does not make the guest OS a Linux distribution.

## Can it be installed on a personal computer?

Use the VM development route in [DEVELOPMENT](https://github.com/BaryonOS/BaryonOS/blob/main/docs/DEVELOPMENT.md). Do not infer an installer, supported daily-use release or physical hardware support from a VM demo. The authoritative limits are in [SECURITY](https://github.com/BaryonOS/BaryonOS/blob/main/SECURITY.md), [current state](https://github.com/BaryonOS/BaryonOS/blob/main/docs/PROJECT-STATE.md) and [release acceptance](https://github.com/BaryonOS/BaryonOS/blob/main/docs/FULL-TEST-RELEASE.md).

## What works today?

Consult [PROJECT-STATE](https://github.com/BaryonOS/BaryonOS/blob/main/docs/PROJECT-STATE.md) and its linked [verification records](https://github.com/BaryonOS/BaryonOS/tree/main/docs/verification). This wiki deliberately keeps no second feature checklist or status log.

## Does local-first mean no internet or external storage?

No. The [privacy contract](https://github.com/BaryonOS/BaryonOS/blob/main/docs/LOCAL-PRIVACY-CONTRACT.md) defines explicit network authority, paired NAS storage and optional opaque encrypted provider storage, with no silent fallback.

## Does the name imply proven safety or quantum speedup?

No. Read [Why Baryon?](https://github.com/BaryonOS/BaryonOS/wiki/Why-Baryon), [Security Model](https://github.com/BaryonOS/BaryonOS/wiki/Security-Model) and [Research Tracks](https://github.com/BaryonOS/BaryonOS/wiki/Research-Tracks) for the distinct concepts and evidence limits.

## What license applies, and how are security problems reported?

Follow [LICENSING](https://github.com/BaryonOS/BaryonOS/blob/main/LICENSING.md) and [SECURITY](https://github.com/BaryonOS/BaryonOS/blob/main/SECURITY.md). Public source visibility does not itself settle licensing, supported releases or a disclosure channel.

## Does every new file have to be converted?

No. The [BYUF release default](https://github.com/BaryonOS/BaryonOS/wiki/Baryon-Universal-Format) applies to new native documents and projects. Opening an existing file must preserve it. Check the original format, available editor support and conversion warnings before creating a copy.

## Does a name in the application list mean the app ships?

An entry in the [professional tasks](https://github.com/BaryonOS/BaryonOS/wiki/Professional-applications) identifies work to verify. Use the [release profiles](https://github.com/BaryonOS/BaryonOS/wiki/Release-and-acceptance) and [recorded results](https://github.com/BaryonOS/BaryonOS/blob/main/docs/PROJECT-STATE.md) to check delivery.

## Can a storage administrator read or recover a document?

The [storage design](https://github.com/BaryonOS/BaryonOS/wiki/Personal-storage) separates space administration from access to content keys. An administrator can remove a stored copy. Recovery needs an independent copy and appropriate access to the data.

## Where is the UI and UX study?

The [illustrated English report](https://github.com/BaryonOS/BaryonOS/blob/main/docs/research/ui-ux-2026-2051.pdf) and [reading guide](https://github.com/BaryonOS/BaryonOS/wiki/UI-and-UX-research) describe three forecasts and how to test the ideas behind them.

---

[Home](https://github.com/BaryonOS/BaryonOS/wiki/Home) · [Canonical project status](https://github.com/BaryonOS/BaryonOS/blob/main/docs/PROJECT-STATE.md)

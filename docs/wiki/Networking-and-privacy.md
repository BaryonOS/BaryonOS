# Networking and privacy

A browser request can succeed at one layer and fail at the next. The [release requirements](https://github.com/BaryonOS/BaryonOS/blob/main/docs/FULL-TEST-RELEASE.md#opslag-netwerk-nas-en-lokale-ai) distinguish four questions.

| Question | Evidence and limits |
|---|---|
| Can the device exchange packets? | The [native service](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/N01-NATIVE-SERVICE.md), [virtio network driver](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/VIRTIO-NET.md) and [TCP implementation](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/NATIVE-TCP.md) cover different stages. A virtual peer exercises a specific route. |
| Can it obtain an address and find a host? | [Configuration](https://github.com/BaryonOS/BaryonOS/blob/main/services/net-config/README.md) and [N02 acceptance](https://github.com/BaryonOS/BaryonOS/blob/main/docs/verification/n02-acceptance-20261203/N02-ACCEPTANCE.md) identify the tested connections, route changes and name resolution. |
| Is the peer the intended server? | The [transport contract](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/N03-NATIVE-TRANSPORT.md), [TLS provider](https://github.com/BaryonOS/BaryonOS/blob/main/services/net-tls/README.md) and [time quality rules](https://github.com/BaryonOS/BaryonOS/blob/main/docs/contracts/TLS-TIME-QUALITY.md) address authentication. Connectivity by itself cannot answer this question. |
| May this process reach this destination? | The [network broker](https://github.com/BaryonOS/BaryonOS/blob/main/services/net-broker/README.md) mediates requests. The [delegation proposal](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/N04-ISSUER-DELEGATION.md) addresses helpers and durable denial. A helper must not silently widen a caller's permission. |

## What remains visible?

The [external observability decision](https://github.com/BaryonOS/BaryonOS/blob/main/docs/decisions/ADR-EXTERNAL-OBSERVABILITY-20261219.md) adds a question beyond payload access. Could an observer link two visits, networks or profiles to the same installation? For example, an identifier sent during device discovery can link sessions even if a document remains unreadable.

Section 5.1 of the [privacy contract](https://github.com/BaryonOS/BaryonOS/blob/main/docs/LOCAL-PRIVACY-CONTRACT.md) assigns checks across discovery, browsing and other exposed surfaces. The [browser research](https://github.com/BaryonOS/BaryonOS/blob/main/docs/PRIVACY-BROWSER-RESEARCH.md) provides background. These requirements need observations from the relevant boundary. A quiet screen provides no evidence about traffic on the wire.

## Controls people can test

The [product cases](https://github.com/BaryonOS/BaryonOS/blob/main/docs/implementation/PRODUCT-TASKS.md#network-access-and-local-sharing) include airplane mode on supported radios and the handling of metered connections. Check the actual radio state after sleep, the visible transfer queue and what resumes. See [personal storage](https://github.com/BaryonOS/BaryonOS/wiki/Personal-storage) for the separate question of who controls the stored content.

---

[Home](https://github.com/BaryonOS/BaryonOS/wiki/Home) · [Project status](https://github.com/BaryonOS/BaryonOS/wiki/Project-status-and-roadmap) · [How to read evidence](https://github.com/BaryonOS/BaryonOS/wiki/Testing-and-Evidence)

# Editorial standard for public content

Status: **binding**. Project owner decision of 22 December 2026. This file is the
single reference for the editorial voice of Baryon OS and Autoference. The
Autoference repository is to link to it and keep no second copy.

## Scope and authority

The standard applies to content written for people outside the project: the product
websites, the public wikis and knowledge bases, user documentation, public technical
documentation, release notes, product announcements, research publications and other
public communication.

Internal engineering records keep the conventions in [`docs/AGENTS.md`](AGENTS.md):
specifications, ADRs, contracts, handoffs and evidence records. Both sets of rules
require that a claim rests on stated evidence. Public content is impersonal as well,
as the root [`AGENTS.md`](../AGENTS.md) requires: it describes the product and its
reasoning, never a person, and it does not use "I" or "we". One exception applies: the pages of the
product website may use "we" for the project, because visitors without technical knowledge
follow that more easily. It never stands for a named person or a company. Technical
documentation stays impersonal. Instructions use the
imperative. A public page may explain a decision in plain argument.

Where this standard and a product contract disagree about a fact, the contract,
the acceptance register and the stored evidence prevail. The standard governs how
something is said, not what is true.

## Voice

The reader should recognise an informed, independent and technically engaged
author, not a marketing department or a generic AI assistant. Each row names the quality and the failure
that lies next to it.

| Aim for | Without becoming |
|---|---|
| Direct | Abrupt |
| Professional | Corporate |
| Analytical | Academic for its own sake |
| Accessible | Simplistic |
| Ambitious | Exaggerated |
| Critical | Dismissive |
| Confident | Falsely certain |
| Human | Chatty |
| Technically precise | Full of jargon |
| Forward-looking | Speculative |

## Structure

Start with the most relevant information. A page or section that introduces a
subject answers, in roughly this order:

1. What it is.
2. Why it matters, and which problem it addresses.
3. How it works.
4. What distinguishes it from existing approaches.
5. What evidence supports the explanation.
6. What limitations remain.

Give context where the reader needs it, but do not delay the subject with an
introduction. Every paragraph carries information. Headings organise the content;
they are not decoration. Use a list when the items are parallel and a reader will
scan them, and prose when the items depend on each other.

The main pages of the website follow stricter rules, because visitors come for
concrete information:

- The page and each section open with a fact. A question or a scene from someone's
  day is not an opening or a heading. An example may follow the fact it explains.
- What works, what is designed and what is missing stay apart, each with its status.
- A change to the text covers all five website languages in one pull request.
- Before editing, check the open pull requests that touch the same pages.

## Evidence before persuasion

Explain the mechanism. A statement that something is faster, safer or more private
is incomplete until it says how, and under which measured conditions.

Public content keeps these kinds of statement apart:

- established facts and measured results;
- scientific findings, with their source;
- architectural decisions and design intentions;
- experimental functionality;
- planned functionality;
- long-term ambitions.

Product pages use four status labels. They follow the project owner's distinction
between realised, experimental and planned functionality and future vision. Every
claim about a capability makes its status clear, through its label or through a
sentence or section that states the status in plain words.

| Label | Meaning | Required basis |
|---|---|---|
| Demonstrated | The behaviour passed its acceptance check. | An accepted criterion or a stored verification record in the repository. The page states the environment, for example an isolated virtual machine. |
| Experimental | Code exists and runs in a limited setting. | Source on `main`, with the limit stated: host only, test build only or a partial path. |
| Planned | The work is specified and on the roadmap. | A roadmap entry, specification or accepted decision. |
| Long-term direction | A design ambition or forecast. | The future vision or a research document, presented as direction. |

An assumption, a forecast or a design objective is never presented as an
established fact. A browser prototype is not evidence of
native function, and a virtual-machine result is not evidence of hardware support.
Where evidence is missing, the page says so. Sources are primary where
possible: technical standards, peer-reviewed research and reproducible
measurements. No citation, benchmark, comparison or
scientific conclusion is invented. Security, privacy and performance claims appear
only with their bounded evidence, in line with the working agreements in the root
[`AGENTS.md`](../AGENTS.md).

## Reasoning and criticism

The projects often ask whether an existing convention is necessary. Public content
shows that reasoning: why a decision was made, why a conventional approach falls short for the problem at
hand, whether a simpler solution exists, which trade-offs a decision carries and how
it fits the wider system.

Criticism of existing technology is specific, proportionate and argued. Existing
approaches receive credit for their strengths. Other products are named only when
the explanation needs the name, for example for compatibility or attribution.

## Language

- Natural British English: "optimisation", "colour", "licence" as a noun.
- Clear sentences of moderate length, with natural variation.
- Active voice where it reads well.
- Precise technical terms where they improve accuracy, explained when the intended
  reader may not know them.
- Plain words over ornate synonyms, and few adjectives.
- Ordinary punctuation and complete sentences. Em dashes are rare.
- Project terminology as fixed in [Naming and IA](design/NAMING-AND-IA.md) and the
  [glossary](wiki/Glossary.md). Product names are not translated.

## Patterns to avoid

Stock phrases signal generic, machine-written marketing copy and are not used:

- "In today's rapidly evolving digital landscape", "In an increasingly connected world"
- "A groundbreaking solution", "A revolutionary approach", "A game-changing innovation"
- "Unlock the full potential", "Seamlessly integrates", "Reimagine the possibilities"
- "The future starts here", "Built for tomorrow", "At the forefront of innovation"
- "More than just an operating system", "Where innovation meets simplicity"
- "Empowering users like never before"

Some constructions may fit occasionally and must not become a formula: "not just X,
but Y", "it's not about X, it's about Y", "whether you are X, Y or Z", "from X to Y
and everything in between". Rhetorical questions, dramatic one-line paragraphs and
motivational conclusions are not introduced for effect. A heading that poses the
question its section answers is not a rhetorical question; the main pages of the
website use statements instead. Sentence openings and
paragraph shapes vary.

## Product communication

A product page persuades through substance. It explains what makes the product
useful and what that means in practice for the reader. It uses no exaggerated
superlatives, no unsupported claims of superiority, no artificial urgency, no
emotional manipulation, no appeal to fear and no unnecessary criticism of other
products. Privacy, security,
accessibility and digital sovereignty are described as concrete architectural and
product commitments, each with its mechanism and its current status.

## Product identity

Both products share this voice and keep their own character.

- **Baryon OS** communicates independence, technological sovereignty, architectural
  coherence, privacy, user autonomy and a willingness to reconsider conventional
  operating-system design.
- **Autoference** communicates reproducibility, measurable optimisation, technical
  intelligence, transparency and practical accessibility.

Not every page is a statement of principle. Many pages only need to explain how a
feature works, how to install the product or how to resolve a problem.

## Adapting to the audience

The principles stay the same; the depth changes.

| Content | Priority |
|---|---|
| Product pages | Clarity, relevance, practical value. |
| User documentation | Actionable steps, predictable structure, understandable explanation. |
| Technical documentation | Accuracy, completeness, reproducibility. |
| Research publications | Transparent method, evidence, critical interpretation. |
| Release notes | Concrete changes, known limitations, effect on the user. |
| Strategic publications | Wider implications, without unsupported prediction. |

Technical content describes the mechanism, the assumptions, the requirements, the
expected behaviour, the limitations, the verification method, known failure
conditions and the practical consequences. Substantive scientific publications use
APA 7 references. Engineering content links directly to sources, specifications and
repository files. An ordinary product page is not loaded with academic references
when a dedicated research or technical page serves the reader better.

## Translation

British English is the editorial source. A translation preserves meaning,
reasoning, tone and degree of certainty, follows the conventions of its own
language and never makes a stronger claim than the source. Technical terminology is
consistent across both products.

## Check before publication

- Is the main point clear at once?
- Does the text say why the subject matters?
- Are the technical claims accurate, and does each carry its status?
- Can a reader tell fact from ambition?
- Is the language natural and professional?
- Does every paragraph contribute something?
- Are marketing expressions gone?
- Is the explanation pitched at its intended reader?
- Are limitations acknowledged where they matter?
- Does it read as the work of an informed human author, not as generic
  machine-written copy?

Authors apply this check themselves. Routine changes need no separate editorial
approval.

## Maintenance

Existing content is reviewed against this standard and improved incrementally.
Accurate and
suitable text is left alone; factual accuracy, source references and established
terminology are preserved. A change to this standard is a project owner decision.

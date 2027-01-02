# Web sync checkpoints

Next sync starts after 59a10bb488eda1c590c1013a6da795e5a1c4a957 (OpenAlgo web main, 2026-12-31 21:33 IST)
The web's v3 look (`701f3032f` and the 3 page commits on it), listed under "Deferred to 1.0.15" in [sync-2026-12-20.md](sync-2026-12-20.md), is carried in 1.0.15. The AI Agent work is NOT carried yet, and comes in 2.0.0 (maintainer, 2027-01-01; first planned for 1.0.16): the 1 Agent commit of `060664993..d043002c9` is listed in [sync-2026-12-27.md](sync-2026-12-27.md), the 3 Agent commits of `5bc37c2d9..adeb23997` are listed under "Deferred to 1.0.16" in [sync-2026-12-24.md](sync-2026-12-24.md), the 1 Agent commit of `e82472bb4..5bc37c2d9` is listed under "Deferred to 1.0.16" in [sync-2026-12-23.md](sync-2026-12-23.md), the 4 Agent commits of `f3615814f..d7bde7b91` are listed under "Deferred to 1.0.15" in [sync-2026-12-22.md](sync-2026-12-22.md), the 5 Agent commits of `5a2b53c22..166c16afe` are listed under "Deferred to 1.0.15" in [sync-2026-12-19.md](sync-2026-12-19.md) (its 4 eval-suite commits go to the evals lane of 1.0.14), the 3 Agent commits of `c3ebf2976..5a2b53c22` are listed under "Deferred to 1.0.15" in [sync-2026-12-18b.md](sync-2026-12-18b.md), the 15 Agent commits of `93dd8287f..c3ebf2976` are listed under "Deferred to 1.0.15" in [sync-2026-12-18.md](sync-2026-12-18.md), the 41 of `847a0f9cb..93dd8287f` under "Deferred to 1.0.14" in [sync-2026-12-16.md](sync-2026-12-16.md), and the 75 of `1c88438ec..847a0f9cb` under "Deferred to 1.0.13" in [sync-2026-12-08.md](sync-2026-12-08.md), the last two headings written before the Agent moved to 1.0.15 (maintainer, 2026-12-17). The Agent port starts from these lists as well as from the line above.

The desktop carries OpenAlgo web's commits about once a week (the
`web-sync` skill). Each sync covers the web commits after the line above,
records what it did with every one of them, adds its row to the table below
and moves the line to the last web commit it covered. Start the next sync
from that line, not from a date.

A web range is written as git reads it: `a..b` is every web commit after
`a`, up to and including `b`.

| Date | Web range | Desktop release | Record |
| --- | --- | --- | --- |
| 2027-01-01 | `d7b7bd0cc..59a10bb48` | 2.0.0 (the sandbox's margin, triggered stops and contract sizes, #2891 and #2908; Firstock, #3009; the Grok Build engine comes with the Agent's engines) | [sync-2027-01-01.md](sync-2027-01-01.md) |
| 2027-01-01 | the Agent up to `59a10bb48` | 2.0.0 (carried in parts: conversations, settings and connectors, bots, what bots keep and may save, cards and charts with the views the Agent puts together, #2746 and #2888; its maps are left out on purpose; moving the Agent as a file, #2758 and #2662; what it starts by itself: check-backs, watches, the Inbox and answers on the alert channels, #2670, #2674 to #2677, #2698, #2748, #2749, #2781, #2846; automations, #2671, #2681, #2726, #2732, #2736, #2740, #2748 and #2756; the chat apps, #2678, #2680, #2710, #2885 and #2887; a connector's own page, #2816; the rest of the Agent's pages, #2669, #2750, #2779, #2795 and #2864) | [agent-chat](agent-chat-2027-01-01.md), [agent-settings](agent-settings-2027-01-01.md), [agent-connectors](agent-connectors-2027-01-01.md), [bots](bots-2027-01-01.md), [bots-2](bots-2-2027-01-01.md), [agent-cards](agent-cards-2027-01-01.md), [move](move-2027-01-01.md), [agent-by-itself](agent-by-itself-2027-01-01.md), [automations](automations-2027-01-01.md), [chat-apps](chat-apps-2027-01-02.md), [agent-pages](agent-pages-2027-01-02.md) |
| 2026-12-31 | `b21278988..d7b7bd0cc` | 2.0.0 (Shoonya's BSE names, tick sizes and charts, #3001, and the same names for Zebu; the three commits carried ahead in 1.0.16) | [sync-2026-12-31.md](sync-2026-12-31.md) |
| 2026-12-30 | `d043002c9..b21278988` | 1.0.16 (Order Book and Trade Book by strategy, #2996; Shoonya's instrument types, #3000; and ahead of the web: BSE's rates from 1 January 2027, #2998, NSE's freeze limits of December, #2997, and Exa for the Agent, #2999) | [sync-2026-12-30.md](sync-2026-12-30.md) |
| 2026-12-27 | `060664993..d043002c9` | 1.0.16 (domutils, the advice after an unclear order answer; the side menu and scroll bars, the account menu, the 2027 holidays, Charts at `/charts`; the scalping stops of #2909 and #2925; positions by strategy, #2972, in [a record of its own](sync-2026-12-27-positions.md); the Fyers OCO GTT; Fyers #2929 and #2932 fixed ahead of the web; its one Agent commit deferred) | [sync-2026-12-27.md](sync-2026-12-27.md) |
| 2026-12-25 | `adeb23997..060664993` | 1.0.15 (Dhan's broken daily candles) | [sync-2026-12-25.md](sync-2026-12-25.md) |
| 2026-12-24 | `5bc37c2d9..adeb23997` | 1.0.15 (Nubra's Market Data V2; its 3 Agent commits deferred to 1.0.16) | [sync-2026-12-24.md](sync-2026-12-24.md) |
| 2026-12-23 | `e82472bb4..5bc37c2d9` | 1.0.15 (Nubra after the close, 30 and 200-level depth, Fyers daily history; its one Agent commit deferred to 1.0.16) | [sync-2026-12-23.md](sync-2026-12-23.md) |
| 2026-12-22 | `f3615814f..e82472bb4` | 1.0.14 (TypeScript 7.1.2; the Fyers chain and Kotak token fixes were already here; its Agent work deferred to 1.0.15) | [sync-2026-12-22.md](sync-2026-12-22.md) |
| 2026-12-21 | `123499819..f3615814f` | 1.0.14 (a box per part of a joined broker key, the Node.js floor and semver; release notes skipped) | [sync-2026-12-21.md](sync-2026-12-21.md) |
| 2026-12-20 | `166c16afe..123499819` | 1.0.14 (the broker pages ask for JSON; the v3 look deferred to 1.0.15) | [sync-2026-12-20.md](sync-2026-12-20.md) |
| 2026-12-19 | `5a2b53c22..166c16afe` | 1.0.14 (RMoney key login; its Agent work deferred to 1.0.15, its eval suites to the evals lane) | [sync-2026-12-19.md](sync-2026-12-19.md) |
| 2026-12-18 | `c3ebf2976..5a2b53c22` | 1.0.14 (CoinDCX; its Agent work deferred to 1.0.15) | [sync-2026-12-18b.md](sync-2026-12-18b.md) |
| 2026-12-18 | `93dd8287f..c3ebf2976` | 1.0.14 (its Agent work deferred to 1.0.15) | [sync-2026-12-18.md](sync-2026-12-18.md) |
| 2026-12-16 | `847a0f9cb..93dd8287f` | 1.0.13 (its Agent work deferred to 1.0.14) | [sync-2026-12-16.md](sync-2026-12-16.md) |
| 2026-12-08 | `1c88438ec..847a0f9cb` | 1.0.12 (its Agent work deferred to 1.0.13) | [sync-2026-12-08.md](sync-2026-12-08.md) |
| 2026-12-03 | `f83592a0b..1c88438ec` | 1.0.11 | [sync-2026-12-03.md](sync-2026-12-03.md) |
| 2026-11-26 | `b53816a76..f83592a0b` | 1.0.10 | [sync-2026-11-26.md](sync-2026-11-26.md) |
| 2026-11-17 | `a1b9e3250..b53816a76` | 1.0.8 and 1.0.9 | [sync-2026-11-17.md](sync-2026-11-17.md) |
| 2026-11-08 | `a9370edf8..a1b9e3250` | 1.0.6 | message of desktop commit `e8d91272` |
| 2026-10-31 | `8a2fbf1d0..a9370edf8` | 1.0.5 | message of desktop commit `4ec8f076` |
| 2026-10-30 | `96e5927e5..8a2fbf1d0` | 1.0.5 | message of desktop commit `8c19b358` |
| not recorded | `df1073cc2..96e5927e5` | not recorded | No triage covers these commits. The Flow port read the web at `96e5927e5` ([flow-2026-10-30.md](flow-2026-10-30.md)). |
| 2026-10-28 | `79fe4cf18..df1073cc2` | 1.0.4 | message of desktop commit `60b49f97` |
| 2026-10-27 | `f3e7de829..79fe4cf18` | 1.0.3 | message of desktop commit `3b8aeef6` |
| not recorded | up to `f3e7de829` | not recorded | not recorded |

Carried on its own, for 1.0.16: positions by strategy (openalgo#2972, merged on
28 December as `522b777f5`), see
[sync-2026-12-27-positions.md](sync-2026-12-27-positions.md). Pass over that
commit when the line above reaches it.

Fixed ahead of the web, for 1.0.16: pull requests #2975, #2982 and #2986, which
were open on 29 December, see
[sync-2026-12-29-open-pull-requests.md](sync-2026-12-29-open-pull-requests.md).
Compare their merged form when the line above reaches it.

The same holds for #2997, #2998 and #2999, open on 30 December:
[sync-2026-12-30.md](sync-2026-12-30.md#carried-ahead-of-the-web).

1.0.7 carried no new web range: its WebSocket parity work was checked
against the web at `a1b9e3250`.

The other files in this folder are notes for OpenAlgo web (defects the
desktop fixed and did not copy, accessibility fixes) and the desktop's
recorded departures from a carried web area (`flow-2026-10-30.md`). Each
sync record names the ones it wrote.

## The second checkpoint: the feed corpus pin

`src-tauri/tests/fixtures/feed_corpus/web_oracle.json` holds `web_sha`, the
web commit whose broker streaming adapters computed every `web.json` in the
feed corpus, and `tool_sha256`, the digest of the oracle's own scripts.
CI's `web-oracle` job checks the corpus against that commit. It is narrower
than the line above: it follows only the web's feed adapters and
order-update service, so a sync moves it only when it carries a change
there (`scripts/feed_corpus/web_expected.py --web <private web tree>
--repin`, on a private clone checked out at the new commit), and it may
stay behind the sync line when the later web commits change no adapter.
Pins so far: `a1b9e3250` (1.0.7 and 1.0.8), `ee123273b` (1.0.9),
`3f4c71e0f`, `5749d4126` and `249916b27` (during the 1.0.10 sync),
`f83592a0b` for 1.0.10's release (`be38b42f`), and `1c88438ec` for 1.0.11
(`8db21114`), which 1.0.12, 1.0.13 and 1.0.14 keep (the 1.0.14 third
sync records why it stays: an RMoney order-update case is needed first) (1.0.13 changes only its
`tool_sha256`, for the Nubra glue's docstring), then `5bc37c2d9` and
`adeb23997` for 1.0.15.

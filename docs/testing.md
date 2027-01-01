# Tests

No test reaches a real store, and no test reads your sign-ins or your list.

| What | Command | What it shows |
|---|---|---|
| Parts | `cargo test --lib` | Each adapter reads the answers of its platform. The comparison finds the same total as brute force |
| State chart | `cargo test --test states` | The real code does exactly the steps of [the chart](workflow.md), in every order of events |
| Commands | `cargo test --test cli` | The real `groceries` command, from the sign-in to the payment, at all seven stores |
| Page | `npm test` in `tests/page` | Every control of the page in Chrome, and the film of the whole workflow |
| Models | `spec/check.sh` | The designs hold in every order of events, and weaker designs fail |
| Private data | `scripts/check-private.sh` | No version of a file and no commit message has an email address, a CPF or a mobile number |

GitHub runs all of them for every pull request. It also runs the linters, checks the dependencies for known vulnerabilities, builds with the oldest supported Rust, and shows the coverage.

## The fake stores

[tests/stores](../tests/stores) has one server that speaks the API of each platform, as strictly as the real one: old tokens fail, Osuper refuses 11 products in one query, and WooCommerce refuses a quantity of zero. Each store sells eight products, and three cheaper ones that only look similar.

The server knows catalogues, fees and carts. Any other request fails the test, so the tests prove that the tool never tries to order.

You can use the tool with the fake stores too:

```bash
cargo run --example stores        # prints its address, for example http://127.0.0.1:50123
export GROCERIES_STORES_URL=http://127.0.0.1:50123 XDG_DATA_HOME=/tmp/groceries-demo
curl -s $GROCERIES_STORES_URL/_cookies/peruzzo | groceries login peruzzo --cookie
groceries sync
```

With `GROCERIES_STORES_URL`, no command can reach a real store.

## The film

`npm test` films the workflow from your request to the payment, and writes `film.gif`, `film.mp4` and `film.md` into `tests/page/results`. GitHub puts the film into a comment on the pull request, and each push replaces it. When the test fails, the film ends where it failed.

The agent in the film repeats a recorded session of a real agent with the skill, in [tests/page/agent/session.json](../tests/page/agent/session.json). The commands run again each time, so a changed answer of the tool shows. The replay costs nothing and needs no key.

Record a new session after you change the skill or the output of a command:

```bash
cd tests/page
npm ci
npx playwright install ffmpeg
npm run agent                     # Claude Code does the job. It uses your login
```

The agent gets a shell that has only the test copy of `groceries`, so it cannot reach your real carts. The test then checks that it chose the right product at each store.

To test a live agent on a pull request, add the label `agent` to it. This needs a secret once:

```bash
claude setup-token
gh secret set CLAUDE_CODE_OAUTH_TOKEN
```

## The models

[spec/Workflow.tla](../spec/Workflow.tla) has the way of one item from the list to the payment, and [docs/workflow.md](workflow.md) has its chart. [spec/Cart.tla](../spec/Cart.tla) has a fill at Treichel, whose store has no safe way to change a cart that somebody else changes at the same moment:

- Adding never changes another product.
- A run that changed another product never reports success.

There is one known limit. You take a product out on the website and add another one, both in the second between two requests of the tool. The number of the line then belongs to your new product, and the tool can change it without a message. So do not change a cart while it fills.

`spec/check.sh` needs Java 11, and `spec/chart.sh` also needs Node 22.18. Both download TLC and the statechart command of pstack once, at a fixed version.

## Before you push

```bash
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
scripts/check-private.sh
```

A public repository keeps what you pushed, so run the last one before each push. `cargo test browser -- --ignored` opens a Chrome window, as a sign-in does, and checks that the tool can read its cookies.

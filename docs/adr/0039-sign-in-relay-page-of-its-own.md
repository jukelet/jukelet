# 0039. The sign-in relay page has a repository and a name of its own

- Status: proposed (the owner chose this in conversation on 2026-12-11; he accepts it by changing this line himself)
- Date: 2026-12-11
- Requirements: V-2, F-SRC-9, NF-SEC-1; Q-03; D240 to D242 of `plan-0.4.md`; changes ADR 0019

## Context and problem statement

A music service sends the browser back to an address registered with the household's app, and Spotify takes only
HTTPS or plain HTTP to a loopback address there. A node on a home network has neither for a phone. Q-03 allowed a
static page of the project to receive the answer. Every household registers that page's address with its app, and
every sign-in's code passes through it.

ADR 0019 lists `jukelet/jukelet.org` as the repository that "includes the static sign-in relay page". That
repository is private and builds the website from a pinned revision of this one. The owner asked that a household
sign in without a terminal (D242), so the page does more than show the address: it sends the browser back to the
node, which finishes the sign-in in the WebUI.

## Decision drivers

- Anyone can read the page that every household's sign-in passes through and check what it does with the code.
- The address does not move: every household's app has it registered.
- The page gives a code to the node and cannot be made to give it to a server on the internet.
- The page changes rarely, and a change of the website does not deploy it.

## Considered options

1. A public repository of its own, `jukelet/auth.jukelet.org`, served at `https://auth.jukelet.org/callback`.
2. The source in this repository (`site/`), copied by the website's build and served at
   `https://jukelet.org/oauth/callback`.
3. The page in the website's repository, as ADR 0019 says.

## Decision outcome

Option 1.

- The repository holds the page, its tests in a browser, the headers it is served with, and the workflow that
  deploys it and then checks the live page. Its licences are the project's (ADR 0026).
- **What the page is given.** The service's answer, `code` or `error`, and `state`. A sign-in begun in the WebUI has
  `state` of the form `<check>.<origin>`. `<check>` is the random value the node compares the answer with.
  `<origin>` is the origin the browser reached the WebUI at, written as the URL standard writes an origin (ASCII, no
  path, no slash at its end), base64url without padding. A sign-in begun on the command line has `<check>` alone.
- **Where it sends the browser.** To `<origin>/accounts/finish`, the WebUI's page that finishes a sign-in, with
  `code` or `error`, and `state`, and nothing else of the address, replacing itself in the history. It does so only
  when the origin is `http` or `https` and its host is one of:
  - an IP address of a loopback, private or link-local range (IPv4 RFC 1918, IPv6 unique local);
  - a name that public DNS does not give out: one label, or one ending in `.local`, `.lan`, `.home`, `.home.arpa`,
    `.internal` or `.localhost`.

  Because only an origin is taken and the path and the words are fixed, the page cannot be used to send a browser to
  another page of a device on the network with words of someone else's choosing. In every other case it shows the
  whole address with a button to copy it, which is the command line's way.
- **What it never does.** It keeps nothing: no storage, no cookie, no service worker. It loads nothing from elsewhere
  and makes no request. Its policy allows its own inline script and style by their hashes. It is served with
  `no-referrer`, `frame-ancestors 'none'` and `no-store`.
- The node checks `state` against the sign-in it began, as it does for a pasted address. The page's checks keep the
  code on the local network; the node's checks keep a stranger's answer out.
- The rest of ADR 0019 stands.

### Consequences

- The format of `state` is the contract between the page and the node. It is written here and tested on both sides,
  because the page and the node are reviewed in different repositories.
- The node's local address passes through the service in `state`. The service learns a private address of the
  household.
- `.lan` and `.home` are common in home routers but reserved by no standard. Should public DNS give out either, the
  page drops it.
- ADR 0019's row for `jukelet/jukelet.org` no longer includes the relay page. A row `jukelet/auth.jukelet.org` is
  added: the relay page, deployed by itself under a name of its own, from 0.4.
- There is one more repository to keep, with its own CI, licence files and deploy secrets.

### Rejected options

- **The source in this repository, served by the website**: every change of the page needs two pull requests, its
  deploy waits for the website's pinned revision, and its address sits among the website's pages. The owner chose a
  name of its own.
- **In the website's repository**: the repository is private, so the page every sign-in passes through could not be
  read.

## Reversibility

Moving the page later breaks every household's registered address, so the address is the costly part. The page's
contents can change at any time, the format of `state` only together with the node.

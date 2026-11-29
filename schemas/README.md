# Published schemas

Generated files (ADR 0019); do not edit them by hand.

| File | What | Generated from |
|---|---|---|
| `openapi.json` | OpenAPI 3.1: the commands, queries and tile images of the application API (ADR 0007) | `jukelet_api::document::openapi` |
| `asyncapi.json` | AsyncAPI 3.0: the event stream | `jukelet_api::document::asyncapi` |

After a change to the types in `crates/jukelet-api`, regenerate and commit them with the change:

```sh
JUKELET_UPDATE_SCHEMAS=1 cargo test -p jukelet-api --test documents
```

A test fails when a file is not what the code generates. The WebUI's types of the API are generated from
`openapi.json` in turn (`npm run api` in `webui/`), and CI checks that they are up to date. The API is not
frozen before 1.0.

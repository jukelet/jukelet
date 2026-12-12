# Published schemas

Generated files (ADR 0019); do not edit them by hand.

| File | What | Generated from |
|---|---|---|
| `openapi.json` | OpenAPI 3.1: the commands, queries and tile images of the application API (ADR 0007) | `jukelet_api::document::openapi` |
| `asyncapi.json` | AsyncAPI 3.0: the event stream | `jukelet_api::document::asyncapi` |
| `config.json` | JSON Schema, draft 2020-12: a configuration document (F-CFG-2, ADR 0005) | `jukelet_core::config::schema` |

After a change to the types in `crates/jukelet-api`, or to the types in `crates/jukelet-core` that a configuration
document is read into, regenerate and commit them with the change:

```sh
JUKELET_UPDATE_SCHEMAS=1 cargo test -p jukelet-api --test documents
JUKELET_UPDATE_SCHEMAS=1 cargo test -p jukelet-core --features schema --test schema
```

`config.json` describes the merge of a configuration's layers. It does not yet allow `$remove`, and it asks for the
fields an entity needs even in a document that only overrides some of them, so an editor pointed at it may flag a
document of a layer that the node reads. It has the patterns of times, periods and anchors, the ranges of numbers and
several defaults as the node reads them. How long a time or a period may be, values that depend on one another and
the references between entities are checked by the node, not by the schema, and the settings of plugins and the
values of behaviours are free-form in it. It describes a document as YAML 1.2 reads it, as the node does: a reader of
YAML 1.1 takes `20:00` written without quotes for the number 1200, so an editor that checks with one refuses a file
the node reads. Times of day are best written in quotes, as `"20:00"`. The schema's own `description` says so too,
for a tool that reads only the schema.

The programs carry `config.json` as it is generated: a node answers it to the query `config.schema`, whole or one
section, and `jukelet config schema` prints it, the program's own or, with `--node`, the node's. A test holds what
they carry to what the core generates.

A test fails when a file is not what the code generates. The WebUI's types of the API are generated from
`openapi.json` in turn (`npm run api` in `webui/`), and CI checks that they are up to date. The API is not
frozen before 1.0.

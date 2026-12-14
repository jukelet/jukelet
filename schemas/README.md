# Published schemas

Generated files (ADR 0019); do not edit them by hand.

| File | What | Generated from |
|---|---|---|
| `openapi.json` | OpenAPI 3.1: the commands, queries and tile images of the application API (ADR 0007) | `jukelet_api::document::openapi` |
| `asyncapi.json` | AsyncAPI 3.0: the event stream | `jukelet_api::document::asyncapi` |
| `config.json` | JSON Schema, draft 2020-12: a configuration document, the merge of the layers (F-CFG-2, ADR 0005) | `jukelet_core::config::schema` |
| `config-layer.json` | JSON Schema, draft 2020-12: one document of a layer, which may say part of an entity or remove one | `jukelet_core::config::layer_schema` |
| `pack.json` | JSON Schema, draft 2020-12: a document of a content pack, other than its manifest (F-COL-2) | `jukelet_core::config::pack_schema` |
| `pack-manifest.json` | JSON Schema, draft 2020-12: a content pack's manifest, `pack.yaml` (F-COL-2) | `jukelet_core::config::pack_manifest_schema` |

After a change to the types in `crates/jukelet-api`, or to the types in `crates/jukelet-core` that a configuration
document is read into, regenerate and commit them with the change:

```sh
JUKELET_UPDATE_SCHEMAS=1 cargo test -p jukelet-api --test documents
JUKELET_UPDATE_SCHEMAS=1 cargo test -p jukelet-core --features schema --test schema
```

`config.json` describes the merge of a configuration's layers: it asks for the fields an entity needs and does not
allow `$remove`. A file of the household's configuration is one document of a layer, which the node merges with the
layers below it, so an editor checks such a file with `config-layer.json`. It is made from `config.json` by the rules
of the merge: where a map is merged by key, every field may be left out and every value may be `{ $remove: true }`,
also beside the other keys of a map; what is inside a list, which is replaced whole, is written whole; the document
says `schema` and has no marker at its top. Keys, types, patterns and ranges are those of `config.json`, so a misspelt
key or a value of the wrong type is still refused; whether an entity has what it needs once the layers are merged
only the node can say. The definitions of entities written in part are named `Partial` and the entity's name.

`pack.json` describes the other documents of a content pack: the sections a pack may have, the keys of its entities
without a namespace (also the rules of a mode), entities written whole and no `$remove`. What a pack may not do beyond
that (an action, a behaviour, a reference outside the pack, a plugin it does not require) `jukelet pack check` says.
`pack-manifest.json` describes `pack.yaml`; the node also checks that the versions are written as Cargo writes them.

`config.json` has the patterns of times, periods and anchors, the ranges of numbers and several defaults as the node
reads them. How long a time or a period may be, values that depend on one another and the references between entities
are checked by the node, not by the schema, and the settings of plugins and the values of behaviours are free-form in
it. Each plugin declares the JSON Schema of its settings, generated from the type it reads them into and kept as a
file of its crate (`plugins/<crate>/schema/<plugin>.json`, the simulators' in `sdk/simulators/schema/`); a node puts
the schemas of the plugins it has into its answer to `config.schema`, each under an instance that names its plugin,
and a setting that grants access says `"writeOnly": true` there. This file stays the core's: `jukelet` links no
plugin. It describes a document as YAML 1.2 reads it, as the node does: a reader of
YAML 1.1 takes `20:00` written without quotes for the number 1200, so an editor that checks with one refuses a file
the node reads. Times of day are best written in quotes, as `"20:00"`. The schema's own `description` says so too,
for a tool that reads only the schema.

The programs carry `config.json` as it is generated, and not yet the other three: a node answers it to the query
`config.schema`, whole or one section, and `jukelet config schema` prints it, the program's own or, with `--node`,
the node's. A test holds what they carry to what the core generates.

A test fails when a file is not what the code generates. The WebUI's types of the API are generated from
`openapi.json` in turn (`npm run api` in `webui/`), and CI checks that they are up to date. The API is not
frozen before 1.0.

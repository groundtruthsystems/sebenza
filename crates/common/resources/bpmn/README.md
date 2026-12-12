# Vendored OMG BPMN 2.0 schemas

`common::bpmn` validates every diagram note against these XML Schemas. They
are embedded in the binary with `include_bytes!`, and the libxml2 resolver
serves only these five names. Nothing is ever fetched at run time.

| File | Namespace | Canonical source | SHA-256 |
|---|---|---|---|
| `BPMN20.xsd` | `http://www.omg.org/spec/BPMN/20100524/MODEL` (entry point) | https://www.omg.org/spec/BPMN/20100501/BPMN20.xsd | `4c5e3d2c8e14c9e51cd0fc9f857ab9f53d761d04ba405be0e652efe8953204a7` |
| `Semantic.xsd` | `http://www.omg.org/spec/BPMN/20100524/MODEL` (included) | https://www.omg.org/spec/BPMN/20100501/Semantic.xsd | `aa37542753e49d53838fc91da3581cf2de28dabd0244ce71ace1baaa707fdadc` |
| `BPMNDI.xsd` | `http://www.omg.org/spec/BPMN/20100524/DI` | https://www.omg.org/spec/BPMN/20100501/BPMNDI.xsd | `1bfaab6a1e3b4184055100b15d1404e3414601fd47768feb7e932b4cd49fe77f` |
| `DC.xsd` | `http://www.omg.org/spec/DD/20100524/DC` | https://www.omg.org/spec/BPMN/20100501/DC.xsd | `b325cd3c0d03628d5a4e10f78a1e8816b4344a2b35c459b4f5ca1a9c71097590` |
| `DI.xsd` | `http://www.omg.org/spec/DD/20100524/DI` | https://www.omg.org/spec/BPMN/20100501/DI.xsd | `62fa0d89138ac5de62152061be07c899a74e7b983c0486dc6803113e1a5f94a2` |

## Provenance

On 2026-12-11, omg.org answered every request for these files with a
Cloudflare challenge page (HTTP 403), so the bytes were not downloaded from
there directly. They were copied unmodified from
`bpmn-moddle@10.4.0/resources/bpmn/xsd/`. That package redistributes the OMG
files, and the frontend's `package-lock.json` already pins it
(`sha512-tzNDPw+jYhu2MzE0/vjgYim2OhXiA8S9Mg5zLnaxhphqFFefygwzpftPk8QQ5DgXz1uAIGepDrKb/EB9lAM0gg==`).
`DI.xsd` starts with a UTF-8 byte-order mark, as the OMG original does.

**Open:** check the SHA-256s above against copies downloaded from omg.org in
a browser, and record the result here.

## Updating

1. Replace the files with the new OMG release. Keep the file names: the
   `xsd:import` and `xsd:include` elements refer to each other by name.
2. Update the table above.
3. Run `cargo test -p common`. `bpmn_validator.rs` checks that the schemas
   compile and that the fixtures still validate.

Do not edit the schemas by hand.

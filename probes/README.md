# Hardware reports

One folder per PC, named after its model, with the files from `UNIMAC\probes\NNN`: `report.json` and the ACPI tables.
`cargo test -p unimac-core` reads every `report.json` here, so a change in the code cannot break a known PC.

Before adding a folder, check that the owner agreed and that no serial number, UUID, MAC address or product key is in it.

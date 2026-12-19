# Improvements in use

`in-use.json` lists the improvements the owner has said yes to, as `Improvement::to_json` writes them. It is what `evals practice --current` reads, so the next practice starts from it.

| Name | Version | Agreed | From |
|---|---|---|---|
| answers | 1-b | 2026-12-19, by the owner in the Part 16 session | Practice on task 2: 3/3 on task 2 (0/3 before), and 3/3 on each of the nine older tasks; 63 runs, 11.80 baht. Version 1-a was refused: it broke task 5. |

A host such as Center installs these with `Improvements::install(improvement, &agreed)` when it makes an agent. Nothing here changes what needs the person's yes.

# Dry: what it is and what comes first

Accepted by the owner on 2027-01-01. It replaces `docs/00-vision-and-scope.md` and the top of the README; the text
accepted on 2026-12-30 (#433) moves to history. Lines marked (proposal) were the author's and were accepted with the text.

## What Dry is

Dry is a toolpath compiler. A design is a program written as code. Dry lowers it to the Dry IR (a resolved toolpath in
physical units), checks and simulates it, and writes the program for one machine. The IR and the engine are the product;
authoring languages and machines hang off them as front ends and back ends. This is the thesis of the first vision
(2026-06-18, commit 3281c943) and it stands.

Reading G-code that Dry did not write is one front end of the compiler (`parse`), and checking it is one pass (`verify`).
It is not a separate product. Its first job is to read back what Dry itself wrote.

## For whom, first

People who write toolpaths as code because a slicer cannot make the print they want. The first is a maker the owner
knows, who has a Bambu Lab X1C.

## Where the code stands (checked on main, 4f283787)

- The compiler has never written a complete printable file. `emit` writes the design's moves, dwells and
  verbatim lines and nothing else: a profile's `start_gcode` and `end_gcode` are parsed and not used, nozzle temperature
  and fan are in the IR and not written (F34), extrusion is relative and `M83` is not written (F43). The IR has no bed
  temperature. The FullControl parity fixtures compare moves only.
- `dry emit` takes a resolved IR, not a design.
- Dry's own reader gets 0.499 mm of filament from Dry's output for `conformance/gcode/square.json`; the IR holds 1.996 mm.

## Stage 1: one design, one complete file, one real print

Done when all six hold. Each is computed by a script in CI from files in the repository; nobody writes "done" by hand.

1. **Complete file.** `dry` takes a design and a machine profile and writes a file a printer can run from cold: start
   sequence, units and modes, temperatures, fan, the design's motion, end sequence.
2. **Program judge.** For a Klipper profile, Klipper executes that file in CI, and the path, filament and speed it reports
   equal the IR within a stated tolerance. A file made wrong on purpose must fail. (CI already runs Klipper for
   `tools/klipper_motion_diff.py`; comparing its reading with the IR is new.)
3. **Read-back.** Dry's own reader gets the same length, filament and extents from the file as the IR holds.
4. **Vendor sequences are reproduced before they are used.** For a printer with closed firmware the start and end come
   from a file the user exported from their own slicer. Dry first fills the templates stored in that file with that
   file's own model values and must get that file's own start and end, line for line, apart from the lines a slicer adds
   around them (progress, limits). If it does not, it refuses to write. CI proves this on the X1C files of
   `conformance/slicer-corpus/`, which already hold these templates; the maker's export stays out of the repository.
5. **Picture.** Next to every written file there is a picture drawn from the file, not from the design.
6. **Machine judge.** The maker prints the trial vase on the X1C. The record (photos, wall, width, height, mass) is
   committed and a script compares it with the design: size within 0.3 mm, mass within 10 % (proposal).

**Step 0, in parallel, with no product code.** The maker exports one file from his slicer; the throwaway spike in
`.stos/spike-bambu/` builds a trial file from it; he tries it on the X1C. This shows whether the printer takes such a
file at all, which nothing here can tell. It blocks nothing: work on gates 1–3 and 5 starts on acceptance.

**Before any file goes to a real printer:** its motion read back equals the design, its vendor sequences passed gate 4,
a person looked at the picture, and someone watches the first layer.

## Stage 2

The 28 gallery designs become complete files for Klipper, Marlin and RepRapFirmware. Gates 1, 3 and 5 hold for each, and
gate 2 for Klipper; Marlin and RepRapFirmware have no outside judge yet. The README, the support matrix and the site then
say only what these gates show. Stage 2 gets its own short spec when stage 1 is closed: none of the 28 designs sets a
temperature and many start above the bed, so whether they are wrapped as they are or made printable is decided then.

## Scope rule

Printing on 3 axes only, until stage 2 is closed. Frozen, with no new work: CNC, laser, plasma, robots and 5 axes, lathe,
the hosted service, Studio, the licence issuer, new proofs.

## Not goals

- Dry does not slice meshes and does not replace a slicer.
- Bambu firmware is not modelled. Its start and end are the vendor's procedures: Dry copies them from the user's file,
  checks its own motion against the limits and reports the vendor's part separately, since it leaves the printable area
  on purpose.
- No sending to printers over a network, and no user interface work.

## A failure even if it works

- A green gate that no printer and no outside program confirms.
- A second product growing beside the compiler.
- The site or the README saying "verified" or "safe" beyond what the gates measure.
- Vendor text in Dry's code, profiles or releases. Bambu's sequences are AGPL and Dry is clean-room
  (`docs/CLEANROOM.md`): they come from the user's file at run time, and no slicer source is read to write Dry code. The
  only copies in the repository are inside the slicer output kept as test corpus and recorded in `docs/17`.
- A file that harms the maker's printer.

---

# Notes for the plan

Not part of the text that replaces `docs/00`. They record how stage 1 is to be built.

## Approaches: how a complete file gets its start and end

- **A. The profile carries the start and end text and `emit` writes them.** Fits open firmware. Gate 2 needs it anyway.
- **B1. A person slices a stand-in shape with the design's footprint and height; Dry puts its motion in between.** No new
  code, but a slicer and a person for every new size: the end sequence lifts to "top of print + 0.5 mm" and the start
  levels the bed under the first layer only.
- **B2. Dry fills the vendor templates itself from one exported file.** One export per printer, filament and plate, then
  any design. A 70-line trial filler reproduced the start and end of 12 sliced files (9 for the X1C, 6 of them
  from `conformance/slicer-corpus/`; 3 for the P2S; one filament, one plate). Needs a small interpreter for the template
  language: conditions, arithmetic, indexing.
- **B3. Dry drives the slicer's command line.** Worked with OrcaSlicer 2.4.2, broke with 2.5.5. Rejected.
- **B4. Dry writes its own start for Bambu.** Cannot be checked without risking the printer. Rejected.

Chosen: A for open firmware, B2 for Bambu.

## Architecture: what stage 1 needs, and no more

- `docs/01` describes a machine-specific level (L3) that the code does not have: each writer goes from L2 to text with its
  own idea of the machine's state. Stage 1 gives printers one machine state (position, absolute or relative extrusion,
  temperatures, fan) that both the writer and the reader use, so that they agree by construction. The state built in
  December (`machine/`, ADR 0004), which nothing uses yet, is the starting point (proposal). Stage 1 moves only the
  writer and the reading of Dry's own files onto it. Reading other programs' files stays as it is, and the order of
  ADR 0004 and `docs/plan.md` (P2–P9) stays suspended.
- The pass manager of `docs/01` §4 is not built, and stage 1 does not need it. `docs/01` will say so.

## Decided for the builder (proposals)

- **Who sets temperatures.** The start sequence owns the cold start: bed and first nozzle temperature come from the
  profile or the exported file. The design owns the print: `emit` writes nozzle temperature and fan whenever the design
  changes them. A design temperature outside the range the exported file states for its filament is refused. The IR gets
  no bed temperature in stage 1.
- **The header of a Bambu file.** The first trial file carries Dry's own header line. OrcaSlicer's preview refuses such a
  file and opens it only while the header says `generated by OrcaSlicer`. If the printer refuses it too, keeping the
  export's header line is the owner's decision, not the builder's.
- **If the X1C takes neither a `.gcode` nor a `.gcode.3mf`,** Bambu and gate 4 leave stage 1 and the owner picks another
  printer for gate 6.

## Left to the builder

- The form of the design input on the command line, and of the picture.
- How the first-layer area and the top of the print for the vendor templates are taken from the IR, and the machine facts
  a profile must hold (printable area, travel limits, the shift between bed and G-code coordinates: 2 mm in Y on the X1C).
- Which lines between layers a Bambu printer needs besides moves (progress, layer number). Stage 1 writes only what the
  print needs.
- The tolerance of gate 2.

## Other documents, once this is accepted

`docs/01` gets the two notes above. In `docs/02`, phases 0–5 lose "Completed" where no complete file closed the gate, and
stages 1–2 replace them. `docs/16` and the README keep only what is shown. The site (`index.html`) is public and changes
only with a separate go-ahead.

# Dry: what it is and what comes first

Accepted by the owner on 2027-01-01. It replaces `docs/00-vision-and-scope.md` and the top of the README; the text
accepted on 2026-12-30 (#433) moves to history. Lines marked (proposal) were the author's and were accepted with the text.

The text it replaces: [history/2026-12-30-product-a-then-b.md](history/2026-12-30-product-a-then-b.md).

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

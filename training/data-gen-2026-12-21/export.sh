#!/bin/bash
# Export the repaired cases to training lines (runs the real steps again in the Fedora container; no GPU). Log: old/finalize.log
cd "$(dirname "$0")/../.."; D=training/data-gen-2026-12-21
echo "start $(date -Is)" > $D/old/export.times
python3 -c '
import sys; sys.path.insert(0,"training/data-gen-2026-12-19"); import finalize
from pathlib import Path
finalize.HERE=Path("training/data-gen-2026-12-21").resolve(); finalize.main("old")' > $D/old/finalize.log 2>&1
echo "end $(date -Is) exit $?" >> $D/old/export.times

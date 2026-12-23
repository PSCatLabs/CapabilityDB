# /// script
# requires-python = "==3.12.*"
# dependencies = ["torch==2.9.1", "transformers==4.57.3", "numpy==2.3.5"]
# ///
"""Writes bge_reference.json with PyTorch, independently of candle.

    uv run bge_reference.py MODEL_FOLDER > bge_reference.json

Tokenises with the pure Python BertTokenizer, not the Rust library that this
crate uses, and pools explicitly: the [CLS] output, scaled to unit length.
"""

import json
import sys
import tempfile
from pathlib import Path

import torch
from transformers import BertModel, BertTokenizer

PREFIX = "Represent this sentence for searching relevant passages: "
LONG = " ".join(
    f"Step {i}: check rope number {i * 37 % 101}, then log the wind and the tide."
    for i in range(60)
)
# name, is a query, prefix on, text
CASES = [
    ("short document", False, True, "Draws a soft shadow under a shape."),
    ("query with prefix", True, True, "how do I make soft edges"),
    ("query without prefix", True, False, "how do I make soft edges"),
    ("long document, cut", False, True, LONG),
    ("non-ASCII document", False, True, "Café naïve: 水彩の境界をぼかす, Übergröße — 50 €, 🎨"),
]

folder = sys.argv[1]
vocabulary = json.loads((Path(folder) / "tokenizer.json").read_text())["model"]["vocab"]
with tempfile.TemporaryDirectory() as scratch:
    path = Path(scratch) / "vocab.txt"
    path.write_text("\n".join(sorted(vocabulary, key=vocabulary.get)) + "\n")
    tokenizer = BertTokenizer(str(path), do_lower_case=True)
assert tokenizer.get_vocab() == vocabulary
model = BertModel.from_pretrained(
    folder, local_files_only=True, attn_implementation="eager", dtype=torch.float32
).eval()

rows = []
for name, query, prefix, text in CASES:
    source = PREFIX + text if query and prefix else text
    inputs = tokenizer(source, truncation=True, max_length=512, return_tensors="pt")
    with torch.no_grad():
        vector = model(**inputs).last_hidden_state[0, 0].double()
    vector = vector / vector.norm()
    rows.append(
        {
            "name": name,
            "query": query,
            "prefix": prefix,
            "text": text,
            "ids": inputs["input_ids"][0].tolist(),
            "vector": [round(x, 8) for x in vector.tolist()],
        }
    )
    print(name, len(rows[-1]["ids"]), "tokens", file=sys.stderr)

print("[\n" + ",\n".join(json.dumps(r, ensure_ascii=False) for r in rows) + "\n]")

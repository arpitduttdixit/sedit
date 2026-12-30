"""Build the optional Smule Renaissance Small resource, never run by the app.

Use Python 3.12 with torch==2.8.0, numpy==2.2.6, coremltools==9.0 and Xcode.
Upstream MIT terms are in src-tauri/models/Smule-LICENSE.txt.
"""
from hashlib import sha256
import importlib.util
from pathlib import Path
import subprocess
import tempfile
import urllib.request

import coremltools as ct
import numpy as np
import torch

REVISION = "12024e3250ace99e566662a2963e6158d104e69c"
BASE = f"https://huggingface.co/smulelabs/Smule-Renaissance-Small/resolve/{REVISION}/"
DEST = Path(__file__).resolve().parents[1] / "src-tauri" / "models"


def download(folder, name, digest):
    with urllib.request.urlopen(BASE + name, timeout=120) as response:
        content = response.read()
    if sha256(content).hexdigest() != digest:
        raise ValueError(f"Unexpected checksum for {name}")
    path = folder / name
    path.write_bytes(content)
    return path


def convert(folder):
    source = download(folder, "model.py",
                      "fa7e05ddbbae180de96142fe70f7815ee0b322a2c03fdc0d73fc60e91884ffa2")
    weights = download(folder, "smule-renaissance-small.pt",
                       "dd73b487ed058fdea66a25915f9f5a50b3d2dd97c03480f268a1d50a00fe2b06")
    spec = importlib.util.spec_from_file_location("renaissance", source)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    model = module.Renaissance()
    model.load_state_dict(torch.load(weights, weights_only=True, map_location="cpu"))
    model.eval()
    example = torch.zeros(1, 2049, 192, 2)
    with torch.inference_mode():
        traced = torch.jit.trace(model, example, check_trace=False)
        converted = ct.convert(
            traced,
            inputs=[ct.TensorType(name="spectrum", shape=example.shape, dtype=np.float32)],
            outputs=[ct.TensorType(name="restored", dtype=np.float32)],
            minimum_deployment_target=ct.target.macOS13,
            compute_precision=ct.precision.FLOAT32,
            skip_model_load=True,
        )
    package = folder / "Renaissance.mlpackage"
    converted.save(str(package))
    subprocess.run(["xcrun", "coremlcompiler", "compile", package, DEST], check=True)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as temp:
        convert(Path(temp))

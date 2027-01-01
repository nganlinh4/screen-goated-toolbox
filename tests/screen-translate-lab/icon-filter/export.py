"""python export.py TARGET: writes the classifier as ONNX and checks that it answers the same."""

import sys

import numpy as np
import onnx
import onnxruntime
import torch
from common import LAB
from learn import Net, load

net = Net()
net.load_state_dict(torch.load(LAB / "icon.pt", map_location="cpu", weights_only=True))
net.eval()
sample = torch.tensor(load("kept")["data"][::400]).float()
torch.onnx.export(
    net,
    sample[:2],
    sys.argv[1],
    input_names=["views"],
    output_names=["chance"],
    dynamic_axes={"views": {0: "boxes"}, "chance": {0: "boxes"}},
    opset_version=17,
)
model = onnx.load(sys.argv[1])
onnx.checker.check_model(model)
session = onnxruntime.InferenceSession(sys.argv[1], providers=["CPUExecutionProvider"])
with torch.no_grad():
    expected = net(sample).numpy()
print(
    "largest difference",
    np.abs(session.run(None, {"views": sample.numpy()})[0] - expected).max(),
    "on",
    len(sample),
    "boxes;",
    len(model.SerializeToString()),
    "bytes;",
    sorted({n.op_type for n in model.graph.node}),
)

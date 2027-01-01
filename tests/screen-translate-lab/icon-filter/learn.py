"""python learn.py [EPOCHS]: trains the classifier and writes icon.pt."""

import sys
import time

import numpy as np
import torch
import torch.nn as nn
import torch.nn.functional as F
from common import LAB

torch.manual_seed(7)
device = "cuda" if torch.cuda.is_available() else "cpu"


def load(split):
    parts = [np.load(p) for p in sorted(LAB.glob(f"patches-{split}*.npz"))]
    return {k: np.concatenate([p[k] for p in parts]) for k in ("data", "icon", "letters", "sheet")}


class View(nn.Module):
    def __init__(self, c):
        super().__init__()
        layer = lambda i, o, s, g=1: nn.Sequential(
            nn.Conv2d(i, o, 3, s, 1, groups=g, bias=False), nn.BatchNorm2d(o), nn.ReLU()
        )
        self.body = nn.Sequential(
            layer(1, c, 1),
            layer(c, c, 2),
            layer(c, 2 * c, 1),
            layer(2 * c, 2 * c, 2),
            layer(2 * c, 3 * c, 1),
            layer(3 * c, 3 * c, 2),
        )

    def forward(self, x):
        return self.body(x).flatten(1)


class Net(nn.Module):
    """Input: gray 0..255, [n, 2, 32, 32]. Output: the chance that the shape is an icon."""

    def __init__(self):
        super().__init__()
        self.shape, self.around = View(20), View(12)
        self.head = nn.Sequential(
            nn.Dropout(0.25), nn.Linear((60 + 36) * 16, 64), nn.ReLU(), nn.Linear(64, 1)
        )

    def score(self, x):
        mean = x.mean((2, 3), keepdim=True)
        x = (x - mean) / (((x - mean) ** 2).mean((2, 3), keepdim=True).sqrt() + 4.0)
        return self.head(torch.cat([self.shape(x[:, :1]), self.around(x[:, 1:])], 1))[:, 0]

    def forward(self, x):
        return torch.sigmoid(self.score(x))


def report(net, split="kept"):
    d = load(split)
    net.eval()
    with torch.no_grad():
        p = (
            torch.cat(
                [net(torch.tensor(part, device=device).float()) for part in np.array_split(d["data"], 40)]
            )
            .cpu()
            .numpy()
        )
    text, icon = ~d["icon"], d["icon"]
    single = np.array([len(x) == 1 for x in d["letters"]])
    for t in (0.5, 0.8, 0.9, 0.95, 0.98, 0.99):
        print(
            f"  over {t}: icons caught {100 * (p[icon] > t).mean():5.1f}%  text lost {100 * (p[text] > t).mean():.2f}%  single characters lost {100 * (p[text & single] > t).mean():.2f}%"
        )
    return d, p


if __name__ == "__main__":
    epochs = int(sys.argv[1]) if len(sys.argv) > 1 else 14
    d = load("learn")
    x, y = torch.tensor(d["data"], device=device), torch.tensor(d["icon"], device=device).float()
    net = Net().to(device)
    print(device, len(x), "examples,", sum(p.numel() for p in net.parameters()), "numbers")
    batch = 512
    steps = epochs * (len(x) // batch)
    optimizer = torch.optim.AdamW(net.parameters(), 2e-3, weight_decay=0.02)
    plan = torch.optim.lr_scheduler.OneCycleLR(optimizer, 4e-3, steps)
    started = time.time()
    for epoch in range(epochs):
        net.train()
        order = torch.randperm(len(x), device=device)
        total = 0
        for i in range(len(x) // batch):
            take = order[i * batch : (i + 1) * batch]
            b, t = x[take].float(), y[take]
            flip = torch.rand(len(b), 1, 1, 1, device=device) < 0.5
            b = torch.where(flip, 255 - b, b)
            b = (b + torch.randn_like(b) * torch.rand(len(b), 1, 1, 1, device=device) * 10).clamp(0, 255)
            loss = F.binary_cross_entropy_with_logits(
                net.score(b), t * 0.99 + 0.002, weight=torch.where(t > 0, 1.0, 2.0)
            )
            optimizer.zero_grad()
            loss.backward()
            optimizer.step()
            plan.step()
            total += loss.item()
        if epoch % 4 == 3 or epoch == epochs - 1:
            print(
                "epoch",
                epoch + 1,
                round(total / (len(x) // batch), 4),
                round(time.time() - started),
                "s",
                flush=True,
            )
            report(net)
    torch.save(net.state_dict(), LAB / "icon.pt")

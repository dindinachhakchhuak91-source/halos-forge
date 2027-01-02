"""Makes the two small graphs of Advance Voice Changer (crates/halos-voice/models).

The graphs hold no weights: each weight points into the original file it came from
(f0G48k.pth and contentvec.bin, both plain zip files with unpacked entries), by offset.
So Halos downloads the files their authors published, never unpickles them, and nothing
has to be converted or hosted again.

    python voice_graphs.py <folder with f0G48k.pth and contentvec.bin> <out folder>

Needs torch, onnx and onnxruntime. Networks: RVC v2 (MIT, RVC-Project) and ContentVec
(MIT, auspicious3000); written down again here, only what is needed to speak.
"""
import io, math, pickle, struct, sys, zipfile
from pathlib import Path

import numpy as np
import onnx
import torch
from onnx import TensorProto, helper
from torch import nn
from torch.nn import functional as F


# ---- where each weight is in its file -------------------------------------------------
class Spot:
    def __init__(self, key, kind, offset, size, stride):
        self.key, self.kind, self.offset, self.size, self.stride = key, kind, offset, size, stride


BYTES = {"HalfStorage": (2, TensorProto.FLOAT16, np.float16), "FloatStorage": (4, TensorProto.FLOAT, np.float32), "LongStorage": (8, TensorProto.INT64, np.int64)}


def spots(path):
    """name -> (dtype, shape, byte offset, byte length), read without running anything."""
    z = zipfile.ZipFile(path)
    entry = next(n for n in z.namelist() if n.endswith("data.pkl"))
    root = entry[: -len("data.pkl")]

    class Name:
        def __init__(self, n):
            self.n = n

        def __call__(self, *a, **k):
            return self

    class Plain(dict):
        """An OrderedDict may carry notes of its own, which a dict can't."""

    class Read(pickle.Unpickler):
        def find_class(self, module, name):
            if name == "_rebuild_tensor_v2":
                return lambda st, off, size, stride, *r: Spot(st[0], st[1], off, size, stride)
            if name == "_rebuild_parameter":
                return lambda data, *r: data
            if name == "OrderedDict":
                return Plain
            return Name(name)

        def persistent_load(self, p):
            return (p[2], p[1].n)

    top = Read(io.BytesIO(z.read(entry))).load()
    top = top.get("model", top.get("weight", top)) if isinstance(top, dict) else top
    raw = open(path, "rb")
    out = {}
    for name, s in top.items():
        if not isinstance(s, Spot):
            continue
        info = z.getinfo(f"{root}data/{s.key}")
        assert info.compress_type == 0, "packed"
        raw.seek(info.header_offset + 26)
        a, b = struct.unpack("<HH", raw.read(4))
        width, dt, np_t = BYTES[s.kind]
        want, n = [], 1
        for d in reversed(s.size):
            want.insert(0, n)
            n *= d
        assert all(x == y or d == 1 for x, y, d in zip(s.stride, want, s.size)), name
        name = name.replace("parametrizations.weight.original0", "weight_g").replace("parametrizations.weight.original1", "weight_v")
        out[name] = (dt, np_t, tuple(s.size), info.header_offset + 30 + a + b + s.offset * width, n * width)
    return out


def load(net, path, table, prefix=""):
    raw = Path(path).read_bytes()
    own = net.state_dict()
    for k in own:
        dt, np_t, shape, at, n = table[prefix + k]
        assert tuple(own[k].shape) == shape, (k, own[k].shape, shape)
        own[k] = torch.from_numpy(np.frombuffer(raw, np_t, n // np.dtype(np_t).itemsize, at).astype(np.float32).reshape(shape))
    net.load_state_dict(own)
    return net.eval()


# ---- layers ---------------------------------------------------------------------------
class Normed(nn.Module):
    """A convolution kept as direction and length (weight norm). `dim` is the one the
    lengths are along."""

    def __init__(self, shape, dim=0, bias=True, turn=False, **conv):
        super().__init__()
        self.weight_g = nn.Parameter(torch.ones([n if i == dim else 1 for i, n in enumerate(shape)]))
        self.weight_v = nn.Parameter(torch.ones(shape))
        self.bias = nn.Parameter(torch.zeros(shape[1] if turn else shape[0])) if bias else None
        self.rest, self.conv, self.turn = [i for i in range(3) if i != dim], conv, turn

    def forward(self, x):
        w = self.weight_v * (self.weight_g / torch.sqrt(torch.sum(self.weight_v * self.weight_v, self.rest, keepdim=True)))
        return (F.conv_transpose1d if self.turn else F.conv1d)(x, w, self.bias, **self.conv)


class Norm(nn.Module):
    def __init__(self, n):
        super().__init__()
        self.gamma, self.beta = nn.Parameter(torch.ones(n)), nn.Parameter(torch.zeros(n))

    def forward(self, x):
        return F.layer_norm(x.transpose(1, 2), self.gamma.shape, self.gamma, self.beta, 1e-5).transpose(1, 2)


class Attention(nn.Module):
    HEADS, REACH = 2, 10

    def __init__(self, n):
        super().__init__()
        self.conv_q, self.conv_k, self.conv_v, self.conv_o = (nn.Conv1d(n, n, 1) for _ in range(4))
        self.d = n // self.HEADS
        self.emb_rel_k = nn.Parameter(torch.zeros(1, 2 * self.REACH + 1, self.d))
        self.emb_rel_v = nn.Parameter(torch.zeros(1, 2 * self.REACH + 1, self.d))

    def split(self, x):
        return x.reshape(1, self.HEADS, self.d, -1).transpose(2, 3)

    def near(self, e, t):
        p = t - self.REACH - 1
        return F.pad(e, (0, 0, p, p)).unsqueeze(0)

    def forward(self, x):
        t, h = x.size(2), self.HEADS
        q, k, v = self.split(self.conv_q(x)) / math.sqrt(self.d), self.split(self.conv_k(x)), self.split(self.conv_v(x))
        rel = F.pad(q @ self.near(self.emb_rel_k, t).transpose(2, 3), (0, 1))
        rel = F.pad(rel.reshape(1, h, t * 2 * t), (0, t - 1)).reshape(1, h, t + 1, 2 * t - 1)[:, :, :t, t - 1 :]
        p = torch.softmax(q @ k.transpose(2, 3) + rel, -1)
        back = F.pad(F.pad(p, (0, t - 1)).reshape(1, h, t * (2 * t - 1)), (t, 0)).reshape(1, h, t, 2 * t)[:, :, :, 1:]
        y = p @ v + back @ self.near(self.emb_rel_v, t)
        return self.conv_o(y.transpose(2, 3).reshape(1, h * self.d, -1))


class Forward(nn.Module):
    def __init__(self, n, wide):
        super().__init__()
        self.conv_1, self.conv_2 = nn.Conv1d(n, wide, 3, padding=1), nn.Conv1d(wide, n, 3, padding=1)

    def forward(self, x):
        return self.conv_2(torch.relu(self.conv_1(x)))


class Encoder(nn.Module):
    def __init__(self, n=192, wide=768, layers=6):
        super().__init__()
        self.attn_layers = nn.ModuleList(Attention(n) for _ in range(layers))
        self.norm_layers_1 = nn.ModuleList(Norm(n) for _ in range(layers))
        self.ffn_layers = nn.ModuleList(Forward(n, wide) for _ in range(layers))
        self.norm_layers_2 = nn.ModuleList(Norm(n) for _ in range(layers))

    def forward(self, x):
        for a, m, f, n in zip(self.attn_layers, self.norm_layers_1, self.ffn_layers, self.norm_layers_2):
            x = m(x + a(x))
            x = n(x + f(x))
        return x


class Words(nn.Module):
    def __init__(self):
        super().__init__()
        self.emb_phone, self.emb_pitch = nn.Linear(768, 192), nn.Embedding(256, 192)
        self.encoder, self.proj = Encoder(), nn.Conv1d(192, 384, 1)

    def forward(self, words, pitch):
        x = (self.emb_phone(words) + self.emb_pitch(pitch)) * math.sqrt(192)
        return self.proj(self.encoder(F.leaky_relu(x, 0.1).transpose(1, 2))).split(192, 1)


class Waves(nn.Module):
    def __init__(self, n=192, layers=3):
        super().__init__()
        self.n = n
        self.cond_layer = Normed((2 * n * layers, 256, 1))
        self.in_layers = nn.ModuleList(Normed((2 * n, n, 5), padding=2) for _ in range(layers))
        self.res_skip_layers = nn.ModuleList(Normed((2 * n if i < layers - 1 else n, n, 1)) for i in range(layers))

    def forward(self, x, g):
        n, out, g = self.n, 0, self.cond_layer(g)
        for i, (a, b) in enumerate(zip(self.in_layers, self.res_skip_layers)):
            y = a(x) + g[:, i * 2 * n : (i + 1) * 2 * n]
            y = b(torch.tanh(y[:, :n]) * torch.sigmoid(y[:, n:]))
            if i < len(self.in_layers) - 1:
                x, y = x + y[:, :n], y[:, n:]
            out = out + y
        return out


class Coupling(nn.Module):
    def __init__(self):
        super().__init__()
        self.pre, self.enc, self.post = nn.Conv1d(96, 192, 1), Waves(), nn.Conv1d(192, 96, 1)

    def forward(self, x, g):
        a, b = x[:, :96], x[:, 96:]
        return torch.cat([a, b - self.post(self.enc(self.pre(a), g))], 1)


class Flow(nn.Module):
    def __init__(self):
        super().__init__()
        self.flows = nn.ModuleDict({str(i * 2): Coupling() for i in range(4)})

    def forward(self, x, g):
        for i in (6, 4, 2, 0):
            x = self.flows[str(i)](torch.flip(x, [1]), g)
        return x


class Block(nn.Module):
    def __init__(self, n, k):
        super().__init__()
        self.convs1 = nn.ModuleList(Normed((n, n, k), dilation=d, padding=(k - 1) * d // 2) for d in (1, 3, 5))
        self.convs2 = nn.ModuleList(Normed((n, n, k), padding=(k - 1) // 2) for _ in range(3))

    def forward(self, x):
        for a, b in zip(self.convs1, self.convs2):
            x = x + b(F.leaky_relu(a(F.leaky_relu(x, 0.1)), 0.1))
        return x


class Source(nn.Module):
    def __init__(self):
        super().__init__()
        self.l_linear = nn.Linear(1, 1)

    def forward(self, x):
        return torch.tanh(self.l_linear(x.unsqueeze(2))).transpose(1, 2)


class Speaker(nn.Module):
    UP, WIDE = (12, 10, 2, 2), (24, 20, 4, 4)

    def __init__(self):
        super().__init__()
        self.m_source, self.conv_pre, self.cond = Source(), nn.Conv1d(192, 512, 7, padding=3), nn.Conv1d(256, 512, 1)
        self.ups, self.noise_convs, self.resblocks = nn.ModuleList(), nn.ModuleList(), nn.ModuleList()
        for i, (u, k) in enumerate(zip(self.UP, self.WIDE)):
            n = 512 >> (i + 1)
            self.ups.append(Normed((2 * n, n, k), turn=True, stride=u, padding=(k - u) // 2))
            s = math.prod(self.UP[i + 1 :])
            self.noise_convs.append(nn.Conv1d(1, n, s * 2, s, s // 2) if i < 3 else nn.Conv1d(1, n, 1))
            self.resblocks.extend(Block(n, k) for k in (3, 7, 11))
        self.conv_post = nn.Conv1d(32, 1, 7, padding=3, bias=False)

    def forward(self, x, tone, g):
        tone = self.m_source(tone)
        x = self.conv_pre(x) + self.cond(g)
        for i in range(4):
            x = self.ups[i](F.leaky_relu(x, 0.1)) + self.noise_convs[i](tone)
            x = sum(self.resblocks[i * 3 + j](x) for j in range(3)) / 3
        return torch.tanh(self.conv_post(F.leaky_relu(x)))


class Voice(nn.Module):
    """words [1,T,768], pitch [1,T] (1..255), tone [1,T*480], noise [1,192,T] and how much
    of each of its 109 speakers [1,109] -> sound [1,T*480] at 48 kHz."""

    def __init__(self):
        super().__init__()
        self.enc_p, self.flow, self.dec, self.emb_g = Words(), Flow(), Speaker(), nn.Embedding(109, 256)

    def forward(self, words, pitch, tone, noise, who):
        g = (who @ self.emb_g.weight).unsqueeze(2)
        m, logs = self.enc_p(words, pitch)
        return self.dec(self.flow(m + torch.exp(logs) * noise, g), tone, g)[:, 0]


class Ears(nn.Module):
    """ContentVec: sound [1,N] at 16 kHz -> what is said, whoever says it, 50 times a second."""

    class Hear(nn.Module):
        def __init__(self, i, k, s):
            super().__init__()
            self.conv = nn.Conv1d(512 if i else 1, 512, k, s, bias=False)
            if i == 0:
                self.layer_norm = nn.GroupNorm(512, 512)

        def forward(self, x):
            x = self.conv(x)
            return F.gelu(self.layer_norm(x) if hasattr(self, "layer_norm") else x)

    class Layer(nn.Module):
        def __init__(self, n=768, wide=3072):
            super().__init__()
            self.attention = nn.ModuleDict({k: nn.Linear(n, n) for k in ("q_proj", "k_proj", "v_proj", "out_proj")})
            self.layer_norm, self.final_layer_norm = nn.LayerNorm(n), nn.LayerNorm(n)
            self.feed_forward = nn.ModuleDict({"intermediate_dense": nn.Linear(n, wide), "output_dense": nn.Linear(wide, n)})

        def forward(self, x):
            a, f = self.attention, self.feed_forward
            q, k, v = (a[i](x).reshape(1, -1, 12, 64).transpose(1, 2) for i in ("q_proj", "k_proj", "v_proj"))
            y = torch.softmax(q / 8.0 @ k.transpose(2, 3), -1) @ v
            x = self.layer_norm(x + a["out_proj"](y.transpose(1, 2).reshape(1, -1, 768)))
            return self.final_layer_norm(x + f["output_dense"](F.gelu(f["intermediate_dense"](x))))

    class Place(nn.Module):
        def __init__(self):
            super().__init__()
            self.conv = Normed((768, 48, 128), dim=2, padding=64, groups=16)

        def forward(self, x):
            return F.gelu(self.conv(x.transpose(1, 2))[:, :, :-1]).transpose(1, 2)

    def __init__(self):
        super().__init__()
        self.feature_extractor = nn.ModuleDict({"conv_layers": nn.ModuleList(self.Hear(i, k, s) for i, (k, s) in enumerate(zip((10, 3, 3, 3, 3, 2, 2), (5, 2, 2, 2, 2, 2, 2))))})
        self.feature_projection = nn.ModuleDict({"layer_norm": nn.LayerNorm(512), "projection": nn.Linear(512, 768)})
        self.encoder = nn.ModuleDict({"pos_conv_embed": self.Place(), "layer_norm": nn.LayerNorm(768), "layers": nn.ModuleList(self.Layer() for _ in range(12))})

    def forward(self, sound):
        x = sound.unsqueeze(1)
        for l in self.feature_extractor["conv_layers"]:
            x = l(x)
        x = self.feature_projection["projection"](self.feature_projection["layer_norm"](x.transpose(1, 2)))
        x = self.encoder["layer_norm"](x + self.encoder["pos_conv_embed"](x))
        for l in self.encoder["layers"]:
            x = l(x)
        return x


# ---- writing it down --------------------------------------------------------------------
def graph(net, args, names, out, axes, table, prefix, file, path):
    b = io.BytesIO()
    torch.onnx.export(net, args, b, input_names=names, output_names=[out], dynamic_axes=axes, opset_version=17, do_constant_folding=False, dynamo=False)
    m = onnx.load_from_string(b.getvalue())
    own, kept, casts = set(net.state_dict()), [], []
    for t in m.graph.initializer:
        if t.name not in own:
            assert len(t.SerializeToString()) < 4096, t.name
            kept.append(t)
            continue
        dt, _, shape, at, n = table[prefix + t.name]
        assert tuple(t.dims) == shape, t.name
        e = TensorProto(name=t.name if dt == TensorProto.FLOAT else t.name + ".half", data_type=dt, dims=shape, data_location=TensorProto.EXTERNAL)
        for k, v in (("location", file), ("offset", at), ("length", n)):
            e.external_data.add(key=k, value=str(v))
        kept.append(e)
        if dt != TensorProto.FLOAT:
            casts.append(helper.make_node("Cast", [e.name], [t.name], to=TensorProto.FLOAT))
    del m.graph.initializer[:]
    m.graph.initializer.extend(kept)
    nodes = casts + list(m.graph.node)
    for n in nodes:
        n.doc_string = ""
    del m.graph.node[:]
    m.graph.node.extend(nodes)
    onnx.save(m, path)
    print(path, Path(path).stat().st_size, "bytes")


def voice_args(t):
    return torch.randn(1, t, 768), torch.randint(1, 255, (1, t)), torch.randn(1, t * 480) * 0.1, torch.randn(1, 192, t) * 0.667, torch.eye(109)[:1]


if __name__ == "__main__":
    src, out = Path(sys.argv[1]), Path(sys.argv[2])
    out.mkdir(parents=True, exist_ok=True)
    vt, et = spots(src / "f0G48k.pth"), spots(src / "contentvec.bin")
    pre = "hubert." if any(k.startswith("hubert.") for k in et) else ""
    voice, ears = load(Voice(), src / "f0G48k.pth", vt), load(Ears(), src / "contentvec.bin", et, pre)
    with torch.no_grad():
        graph(voice, voice_args(60), ["words", "pitch", "tone", "noise", "who"], "sound", {"words": {1: "t"}, "pitch": {1: "t"}, "tone": {1: "n"}, "noise": {2: "t"}, "sound": {1: "n"}}, vt, "", "f0G48k.pth", str(out / "voice.onnx"))
        graph(ears, (torch.randn(1, 16000) * 0.1,), ["sound"], "words", {"sound": {1: "n"}, "words": {1: "t"}}, et, pre, "contentvec.bin", str(out / "ears.onnx"))
        # The graphs, at another length, must say what the networks say.
        import onnxruntime as ort, shutil, tempfile

        with tempfile.TemporaryDirectory(dir=src) as d:
            for f in ("voice.onnx", "ears.onnx"):
                shutil.copy(out / f, d)
            for f in ("f0G48k.pth", "contentvec.bin"):
                shutil.copy(src / f, d)
            for f, net, a, names in (("voice.onnx", voice, voice_args(137), ["words", "pitch", "tone", "noise", "who"]), ("ears.onnx", ears, (torch.randn(1, 30123) * 0.1,), ["sound"])):
                s = ort.InferenceSession(f"{d}/{f}", providers=["CPUExecutionProvider"])
                y = s.run(None, {k: v.numpy() for k, v in zip(names, a)})[0]
                z = net(*a).numpy()
                print(f, y.shape, "furthest apart", float(np.abs(y - z).max()), "of", float(np.abs(z).max()))
                assert np.abs(y - z).max() < 2e-3 * max(1.0, np.abs(z).max())
                del s

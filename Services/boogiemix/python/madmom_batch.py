"""Runs a madmom BLSTM ensemble's networks side by side instead of one after another.

madmom's beat and downbeat trackers average 8 bidirectional LSTM networks. madmom steps through every frame of
every network in Python (8 networks x 2 directions x 3 layers x one loop per frame), so the Python overhead, not
the arithmetic, is what takes the time: ~14 s of a 4-minute track. Here all 16 (network, direction) LSTMs of a layer
step through the frames together, one batched matrix product per frame, and each layer's input weights are applied
to the whole track at once.

The arithmetic is madmom's own (same weights, peepholes, gate order and activation functions); only the order of
some float32 additions changes. On 14 library tracks the activations differed by at most 4e-3 (typically 1e-5) and
every beat and downbeat came out the same, at about a quarter of the time (the DBN tracking afterwards is unchanged).

Only ensembles whose networks all have the same shape are batched (every madmom BLSTM model does); anything else is
left to madmom (`batch_ensemble` returns False).
"""
import numpy as np


def _lstm_layers_match(layers):
    """True when every layer is a peephole LSTMLayer of the same shape (what `_run_lstms` handles)."""
    from madmom.ml.nn.layers import LSTMLayer
    first = layers[0]
    if not all(type(layer) is LSTMLayer for layer in layers):
        return False
    shape = (first.input_gate.weights.shape, first.cell.recurrent_weights.shape)
    for layer in layers:
        gates = (layer.input_gate, layer.forget_gate, layer.output_gate)
        if any(gate.peephole_weights is None for gate in gates):
            return False
        if (layer.input_gate.weights.shape, layer.cell.recurrent_weights.shape) != shape:
            return False
    return True


def _run_lstms(layers, inputs):
    """Activates B LSTM layers of the same shape together.

    inputs: (B, frames, num_inputs), one sequence per layer. Returns (B, frames, num_hiddens), the same as
    `np.stack([layer.activate(x) for layer, x in zip(layers, inputs)])`.
    """
    def gates(layer):
        return layer.input_gate, layer.forget_gate, layer.cell, layer.output_gate

    n = layers[0].cell.bias.size
    weights = np.stack([np.concatenate([g.weights for g in gates(l)], axis=1) for l in layers])  # (B, in, 4n)
    bias = np.stack([np.concatenate([g.bias for g in gates(l)]) for l in layers])  # (B, 4n)
    recurrent = np.stack([np.concatenate([g.recurrent_weights for g in gates(l)], axis=1) for l in layers])  # (B, n, 4n)
    peep_i = np.stack([l.input_gate.peephole_weights for l in layers])
    peep_f = np.stack([l.forget_gate.peephole_weights for l in layers])
    peep_o = np.stack([l.output_gate.peephole_weights for l in layers])
    first = layers[0]
    gate_fn, cell_fn, out_fn = first.input_gate.activation_fn, first.cell.activation_fn, first.activation_fn

    # Input weights and bias for every frame at once, laid out frame-major for the loop.
    projected = np.ascontiguousarray((np.matmul(inputs, weights) + bias[:, None, :]).transpose(1, 0, 2))
    prev = np.stack([l.init for l in layers]).astype(projected.dtype)
    state = np.stack([l.cell_init for l in layers]).astype(projected.dtype)
    out = np.empty((projected.shape[0], len(layers), n), dtype=projected.dtype)
    for t in range(projected.shape[0]):
        x = projected[t]
        r = np.matmul(prev[:, None, :], recurrent)[:, 0, :]
        ig = gate_fn(x[:, :n] + state * peep_i + r[:, :n])
        fg = gate_fn(x[:, n:2 * n] + state * peep_f + r[:, n:2 * n])
        cell = cell_fn(x[:, 2 * n:3 * n] + r[:, 2 * n:3 * n])
        state = cell * ig + state * fg
        og = gate_fn(x[:, 3 * n:] + state * peep_o + r[:, 3 * n:])
        prev = out_fn(state) * og
        out[t] = prev
    return out.transpose(1, 0, 2)


def networks_batchable(networks):
    """True when the networks are BLSTM stacks of the same shape ending in one feed-forward layer."""
    from madmom.ml.nn.layers import BidirectionalLayer, FeedForwardLayer
    if not networks:
        return False
    depth = len(networks[0].layers)
    if depth < 2 or any(len(net.layers) != depth for net in networks):
        return False
    for index in range(depth - 1):
        layers = [net.layers[index] for net in networks]
        if not all(type(layer) is BidirectionalLayer for layer in layers):
            return False
        if not _lstm_layers_match([l.fwd_layer for l in layers] + [l.bwd_layer for l in layers]):
            return False
    return all(isinstance(net.layers[-1], FeedForwardLayer) for net in networks)


def ensemble_outputs(networks, data):
    """`[net(data) for net in networks]`, with the networks' LSTM layers run side by side."""
    k = len(networks)
    if data.ndim < 2:
        data = np.atleast_2d(data)
    hidden = np.broadcast_to(data, (k,) + data.shape)
    for index in range(len(networks[0].layers) - 1):
        layers = [net.layers[index] for net in networks]
        # Forward LSTMs read the frames in order, backward ones reversed (madmom's BidirectionalLayer).
        both = np.concatenate([hidden, hidden[:, ::-1]], axis=0)
        out = _run_lstms([l.fwd_layer for l in layers] + [l.bwd_layer for l in layers], both)
        hidden = np.concatenate([out[:k], out[k:, ::-1]], axis=2)  # hstack(fwd, bwd) per network
    outputs = []
    for i, net in enumerate(networks):
        out = net.layers[-1].activate(hidden[i])
        # As NeuralNetwork.process: a one-column prediction (the beat tracker's) comes out flat.
        outputs.append(out.ravel() if out.ndim == 2 and out.shape[1] == 1 else out)
    return outputs


class _BatchedNetworks:
    """Stands in for the ensemble's ParallelProcessor of networks (a plain callable, as madmom allows)."""

    def __init__(self, networks):
        self.networks = networks

    def __call__(self, data):
        return ensemble_outputs(self.networks, data)


def find_ensemble(processor):
    """The NeuralNetworkEnsemble inside a madmom processor chain, or None."""
    from madmom.ml.nn import NeuralNetworkEnsemble
    for child in getattr(processor, 'processors', []):
        if isinstance(child, NeuralNetworkEnsemble):
            return child
    return None


def batch_ensemble(processor):
    """Makes a madmom RNN beat/downbeat processor run its networks side by side. False when it can't."""
    ensemble = find_ensemble(processor)
    if ensemble is None or not ensemble.processors:
        return False
    networks = getattr(ensemble.processors[0], 'processors', None)
    if not networks or not networks_batchable(networks):
        return False
    ensemble.processors[0] = _BatchedNetworks(list(networks))
    return True

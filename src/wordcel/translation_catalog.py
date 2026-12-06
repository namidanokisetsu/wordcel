"""Pinned managed models, independent of runtime hardware."""
DEFAULT_ENDPOINT = "http://127.0.0.1:8766/v1"
DEFAULT_MODEL = "hy-mt3"

MODELS = {
    "quality": dict(name="Hy-MT3-7B Q8_0", label="Quality", quantization="Q8_0", memory=12 * 1024**3,
                    repo="Hy-MT3-7B-GGUF", revision="4447cb3fa166b0a9b7219fe942a7fa979ac46423",
                    file="Hy-MT3-7B-Q8_0.gguf", size=8725748608,
                    sha256="f116ef733c802630375183ba5f6c8f92506f2d354ed708f5b2b9efb7cf621849"),
    "lightweight": dict(name="Hy-MT3-1.8B Q8_0", label="Lightweight", quantization="Q8_0", memory=4 * 1024**3,
                        repo="Hy-MT3-1.8B-GGUF", revision="02969629feae5b30a9c084179517a5de188f8862",
                        file="Hy-MT3-1.8B-Q8_0.gguf", size=1908528448,
                        sha256="03e246991a57d31fe01ac203331e032eabd327ffd0098e570411b811f6119af8"),
    "compact": dict(name="Hy-MT3-1.8B Q4_K_M", label="Compact", quantization="Q4_K_M", memory=3 * 1024**3,
                    repo="Hy-MT3-1.8B-GGUF", revision="02969629feae5b30a9c084179517a5de188f8862",
                    file="Hy-MT3-1.8B-Q4_K_M.gguf", size=1348432160,
                    sha256="bae6e591103654ff43ef0de7d1492f6e6df1f955505f6bb2cc52e86fc399a942"),
}

# Recognize these files in Storage and resource archives after upgrading.
RETIRED_MODELS = {
    "quality": dict(name="Hy-MT2-7B Q8_0", file="HY-MT2-7B-Q8_0.gguf", size=7981928896,
                    sha256="58b3ad55dd6f6fa08c695cddc34fb5f8f708a844f78ae10508071914b0ed67c0"),
    "lightweight": dict(name="Hy-MT2-1.8B Q8_0", file="Hy-MT2-1.8B-Q8_0.gguf", size=1908528192,
                        sha256="5c3fe0b1408a5ceb0143184ef247b11b579c525f4b02b060e6c851bb76fef1a4"),
    "compact": dict(name="Hy-MT2-1.8B Q4_K_M", file="Hy-MT2-1.8B-Q4_K_M.gguf", size=1133080448,
                    sha256="dc5f44fcf1fa496ee7ad725982c0c8c553a4de00259b53af84c4b89fb0c06699"),
}


def model_label(identity, directory=None):
    model = MODELS.get(identity)
    if model is None:
        from wordcel.translation_models import model_spec
        model = model_spec(identity, directory)
    if not isinstance(model, dict):
        raise KeyError(identity)
    return f'{model["label"]} ({model["size"] / 1e9:.2g} GB)'


def recommend_model(available_memory, gpu_memory=None, offload=False):
    """Reserve 2 GiB for the OS; budgets include weights, 8K context and buffers.

    Unknown or insufficient memory recommends no download. GPU memory contributes
    only with verified full offload.
    """
    if available_memory is None:
        return None
    budget = max(0, available_memory - 2 * 1024**3)
    if offload and gpu_memory is not None:
        budget = min(budget, gpu_memory)
    return "compact" if budget >= MODELS["compact"]["memory"] else None


def fit_message(identity, available_memory, gpu_memory=None, offload=False):
    if identity not in MODELS:
        return "Memory needs depend on the model and context size"
    model = MODELS[identity]
    if available_memory is None:
        return "Available memory unknown; choose a model explicitly"
    budget = max(0, available_memory - 2 * 1024**3)
    if offload and gpu_memory is not None:
        budget = min(budget, gpu_memory)
    return ("Estimated memory fits" if budget >= model["memory"] else "Available memory may be insufficient") + \
        f'; about {model["memory"] / 1024**3:g} GiB plus 2 GiB for the system'

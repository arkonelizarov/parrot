import { create } from "zustand";
import { useModelStore } from "@/stores/modelStore";
import { downloadStateOf } from "./downloadState";

/** The models Parrot offers, as `OFFERED_MODELS` in managers/model.rs lists them. */
export const FAST_MODEL =
  "handy-computer/gigaam-v4-e2e-rnnt-gguf/gigaam-v4-e2e-rnnt-Q8_0.gguf";
export const ENGLISH_MODEL =
  "handy-computer/parakeet-ultra-gguf/parakeet-ultra-Q8_0.gguf";

/** The download that becomes the model in use when it's done. */
const useTarget = create<{ id: string | null }>(() => ({ id: null }));

/** Use a model, downloading it first if needed. The last one picked wins. */
export const pickModel = async (id: string) => {
  useTarget.setState({ id });
  const store = useModelStore.getState();
  const onDisk = store.models.find((m) => m.id === id)?.is_downloaded;
  const ready =
    onDisk ||
    (!(id in store.downloadingModels) && (await store.downloadModel(id)));
  if (useTarget.getState().id !== id) return;
  if (ready) await useModelStore.getState().selectModel(id);
  useTarget.setState({ id: null });
};

export const cancelPick = (id: string) => {
  useTarget.setState({ id: null });
  void useModelStore.getState().cancelDownload(id);
};

/** The model picked, whether it can dictate yet, and its download. */
export const useModelChoice = () => {
  const target = useTarget((s) => s.id);
  const store = useModelStore();
  const id = target || store.currentModel || FAST_MODEL;
  const download = downloadStateOf(store, id);
  return {
    id,
    download,
    loading: store.loading,
    /** Dictation works now, perhaps with the previous model. */
    usable:
      !!store.currentModel &&
      downloadStateOf(store, store.currentModel).state === "ready",
  };
};

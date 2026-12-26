// Ollama's own store is outside the models folder (models-folder.md section 12): KAgent no longer downloads into it or copies a file
// into it. The daemon refuses both with the same sentence (`pull::OLLAMA_STORE`); the page says it where the buttons were.
export const OLLAMA_STORE =
  "Ollama keeps its own store outside the models folder, so KAgent no longer downloads models into it or copies files into it: add models to the models folder instead (Install from the Hub on this page).";

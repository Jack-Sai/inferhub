/**
 * 系统文件/目录选择。走 Tauri dialog 插件，不自行实现浏览器端选择器。
 */

import { open } from "@tauri-apps/plugin-dialog";

export async function pickExecutable(title = "选择引擎可执行文件"): Promise<string | null> {
  const selected = await open({
    title,
    multiple: false,
    directory: false,
    filters: [{ name: "可执行文件", extensions: ["exe", "bin", "sh", "py", "js", ""] }],
  });
  return typeof selected === "string" ? selected : null;
}

export async function pickDirectory(title = "选择目录"): Promise<string | null> {
  const selected = await open({ title, multiple: false, directory: true });
  return typeof selected === "string" ? selected : null;
}

export async function pickModelFile(title = "选择模型文件"): Promise<string | null> {
  const selected = await open({
    title,
    multiple: false,
    directory: false,
    filters: [{ name: "模型文件", extensions: ["gguf", "basalt", "safetensors", "bin", "strata", "onnx"] }],
  });
  return typeof selected === "string" ? selected : null;
}

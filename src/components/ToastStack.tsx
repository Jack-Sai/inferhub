import { dismissToast, toastStore } from "../lib/toast";
import { useStoreValue } from "../lib/store";

export function ToastStack() {
  const { items } = useStoreValue(toastStore);
  if (items.length === 0) return null;

  return (
    <div className="toast-stack" role="status" aria-live="polite">
      {items.map((item) => (
        <div key={item.id} className={item.level === "info" ? "toast" : `toast ${item.level}`}>
          <div className="toast-text">{item.text}</div>
          <button className="toast-close" onClick={() => dismissToast(item.id)} aria-label="关闭提示">
            ×
          </button>
        </div>
      ))}
    </div>
  );
}

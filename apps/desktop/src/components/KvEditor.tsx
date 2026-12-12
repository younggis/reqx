import { useId } from "react";
import { Plus, Trash2 } from "lucide-react";
import type { KeyValueItem } from "../types";
import { kv } from "../types";

interface Props {
  items: KeyValueItem[];
  onChange: (items: KeyValueItem[]) => void;
  placeholderKey?: string;
  placeholderValue?: string;
  /** 常用 Key 自动补全（如 Header 名称）。 */
  suggestions?: string[];
}

export function KvEditor({ items, onChange, placeholderKey = "Key", placeholderValue = "Value", suggestions }: Props) {
  const listId = useId();
  const update = (index: number, patch: Partial<KeyValueItem>) => {
    const next = items.map((item, i) => (i === index ? { ...item, ...patch } : item));
    onChange(next);
  };
  return (
    <div className="scroll" style={{ maxHeight: 280 }}>
      <table className="table">
        <thead>
          <tr>
            <th style={{ width: 32 }}></th>
            <th style={{ width: "35%" }}>{placeholderKey}</th>
            <th>{placeholderValue}</th>
            <th style={{ width: 32 }}></th>
          </tr>
        </thead>
        <tbody>
          {items.map((item, index) => (
            <tr key={index}>
              <td>
                <input
                  type="checkbox"
                  checked={item.enabled}
                  onChange={(e) => update(index, { enabled: e.target.checked })}
                />
              </td>
              <td>
                <input
                  className="w-full mono"
                  value={item.key}
                  placeholder={placeholderKey}
                  list={suggestions?.length ? listId : undefined}
                  onChange={(e) => update(index, { key: e.target.value })}
                />
              </td>
              <td>
                <input
                  className="w-full mono"
                  value={item.value}
                  placeholder={placeholderValue}
                  onChange={(e) => update(index, { value: e.target.value })}
                />
              </td>
              <td>
                <button
                  title="删除"
                  onClick={() => onChange(items.filter((_, i) => i !== index))}
                >
                  <Trash2 size={13} />
                </button>
              </td>
            </tr>
          ))}
        </tbody>
      </table>
      <button className="mt-2" onClick={() => onChange([...items, kv("", "")])}>
        <Plus size={13} className="inline mr-1" /> 添加一行
      </button>
      {suggestions?.length ? (
        <datalist id={listId}>
          {suggestions.map((name) => <option key={name} value={name} />)}
        </datalist>
      ) : null}
    </div>
  );
}

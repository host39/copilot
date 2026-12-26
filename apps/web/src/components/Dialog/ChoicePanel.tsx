import { Modal } from "@web/components/Dialog/Modal";
import { usePhone } from "@web/hooks/usePhone";
import type { CSSProperties, ReactNode } from "react";

type ChoicePanelProps = {
  title: string;
  onClose: () => void;
  /** Position and size beside the trigger on wider screens. */
  className: string;
  style?: CSSProperties;
  children: ReactNode;
};

/** Mount only for an open menu. The phone sheet uses the model picker's focus and Back handling. */
export function ChoicePanel({ title, onClose, className, style, children }: ChoicePanelProps) {
  const phone = usePhone();
  if (!phone) {
    return (
      <div className={className} style={style}>
        {children}
      </div>
    );
  }
  return (
    <Modal open placement="sheet" title={title} onClose={onClose}>
      {children}
    </Modal>
  );
}

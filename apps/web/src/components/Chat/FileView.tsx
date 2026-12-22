import { FileChip } from "@web/components/Chat/FileChip";
import { ImageView } from "@web/components/Chat/ImageView";

/** A file in a message: an image shows itself, any other file is a chip that downloads it. */
export function FileView({
  fileId,
  name,
  image,
}: {
  fileId: string;
  name: string;
  image: boolean;
}) {
  return image ? (
    <ImageView fileId={fileId} name={name} />
  ) : (
    <FileChip fileId={fileId} name={name} />
  );
}

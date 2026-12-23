// What plugins `write` on this device: one IndexedDB store, apart for each plugin. It is not
// sealed, so a plugin keeps keys with `writeSecret`.

const DATABASE = "copilot-plugins";
const VALUES = "values";
/** The most one plugin stores, in characters of its keys and values. */
const PLUGIN_MAX_LENGTH = 5 * 1_024 * 1_024;

type Entry = { serverId: string; key: string; value: string };

export type PluginStorage = {
  read: (serverId: string, key: string) => Promise<string | null>;
  write: (serverId: string, key: string, value: string | null) => Promise<void>;
  /** Deletes what one plugin stored, or everything. */
  clear: (serverId?: string) => Promise<void>;
};

function done<T>(request: IDBRequest<T>): Promise<T> {
  return new Promise((resolve, reject) => {
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
}

async function withValues<T>(
  mode: IDBTransactionMode,
  work: (values: IDBObjectStore) => Promise<T>
): Promise<T> {
  const opening = indexedDB.open(DATABASE, 1);
  opening.onupgradeneeded = () => {
    opening.result.createObjectStore(VALUES, { keyPath: ["serverId", "key"] });
  };
  const database = await done(opening);
  try {
    const transaction = database.transaction(VALUES, mode);
    const finished = new Promise<void>((resolve, reject) => {
      transaction.oncomplete = () => resolve();
      transaction.onabort = () => reject(transaction.error);
    });
    // Handled below, unless the work fails first.
    finished.catch(() => undefined);
    const result = await work(transaction.objectStore(VALUES));
    await finished;
    return result;
  } finally {
    database.close();
  }
}

const all = (serverId: string) => IDBKeyRange.bound([serverId], [serverId, []]);
const length = ({ key, value }: Entry) => key.length + value.length;

export const storage: PluginStorage = {
  read: (serverId, key) =>
    withValues("readonly", async (values) => {
      const entry: Entry | undefined = await done(values.get([serverId, key]));
      return entry?.value ?? null;
    }),
  write: (serverId, key, value) =>
    withValues("readwrite", async (values) => {
      if (value === null) {
        await done(values.delete([serverId, key]));
        return;
      }
      const next = { serverId, key, value };
      const entries: Entry[] = await done(values.getAll(all(serverId)));
      const others = entries.filter((entry) => entry.key !== key);
      const total = others.reduce((sum, entry) => sum + length(entry), length(next));
      if (total > PLUGIN_MAX_LENGTH) throw new Error("The plugin's storage is full.");
      await done(values.put(next));
    }),
  clear: (serverId) =>
    withValues("readwrite", async (values) => {
      await done(serverId === undefined ? values.clear() : values.delete(all(serverId)));
    }),
};

export interface FlatRow {
  kind: string;
  collectionRoot: string;
  id?: string | null;
  name: string;
  path: string;
  method?: string | null;
  url?: string | null;
  status?: string | null;
  reason?: string | null;
  depth: number;
  hasChildren: boolean;
  collapsed: boolean;
}

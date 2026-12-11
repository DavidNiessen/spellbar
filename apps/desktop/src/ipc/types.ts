// Friendly names for the generated wire types. The `_Serialize` variants are what the main
// process sends; the UI only ever receives those.
export type {
  Accessory,
  ActionOutcome_Serialize as ActionOutcome,
  ActionSpec_Serialize as ActionSpec,
  CommandError,
  Icon,
  Item_Serialize as Item,
  ItemKind,
  ScoreBreakdown,
  ScoredItem_Serialize as ScoredItem,
  SearchResponse_Serialize as SearchResponse,
  Section_Serialize as Section,
  SectionKind,
} from "./bindings.gen";

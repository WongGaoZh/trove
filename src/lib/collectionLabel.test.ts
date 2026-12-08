import { describe, expect, it } from "vitest";
import { collectionDisplayName } from "./collectionLabel";

describe("collectionDisplayName", () => {
  it("disambiguates collections with the same business name using their directory name", () => {
    const collections = [
      { name: "Demo Collection", root: "/tmp/collections/Host" },
      { name: "Demo Collection", root: "/tmp/collections/Host Two" },
    ];

    expect(collectionDisplayName(collections[0], collections)).toBe(
      "Demo Collection · Host",
    );
    expect(collectionDisplayName(collections[1], collections)).toBe(
      "Demo Collection · Host Two",
    );
  });

  it("keeps unique names and falls back to the collection directory", () => {
    const collections = [
      { name: "Orders", root: "/tmp/collections/orders" },
      { name: null, root: "/tmp/collections/payments" },
    ];

    expect(collectionDisplayName(collections[0], collections)).toBe("Orders");
    expect(collectionDisplayName(collections[1], collections)).toBe("payments");
  });
});

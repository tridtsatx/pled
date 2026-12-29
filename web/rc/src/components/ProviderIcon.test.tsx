import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { brandIconKey, ProviderIcon } from "./ProviderIcon";
import { DESKTOP_CLOUD_PATH, DotsThreeIcon, StarIcon } from "./PledIcons";

describe("ProviderIcon safety & brand fidelity", () => {
  it("guards lookups against prototype keys", () => {
    expect(brandIconKey("toString")).toBeNull();
    expect(brandIconKey("constructor")).toBeNull();
    expect(brandIconKey("__proto__")).toBeNull();
    const html = renderToStaticMarkup(<ProviderIcon provider="toString" />);
    expect(html).toContain(DESKTOP_CLOUD_PATH);
  });

  it("resolves host fallbacks and preserves fillOpacity on multi-layer logos", () => {
    expect(brandIconKey("custom-qwen", "https://dashscope.aliyuncs.com/v1")).toBe("qwen");
    expect(brandIconKey("my-proxy", "https://api.deepseek.com/v1")).toBe("deepseek");

    const lmHtml = renderToStaticMarkup(<ProviderIcon provider="lmstudio" />);
    expect(lmHtml).toContain('fill-opacity="0.3"');

    const volcHtml = renderToStaticMarkup(<ProviderIcon provider="volcengine" />);
    expect(volcHtml).toContain('fill-opacity="0.5"');
  });

  it("exposes role=img on labeled filled icons", () => {
    expect(renderToStaticMarkup(<StarIcon filled aria-label="Starred" />)).toContain('role="img"');
    expect(renderToStaticMarkup(<DotsThreeIcon aria-label="More actions" />)).toContain('role="img"');
  });
});

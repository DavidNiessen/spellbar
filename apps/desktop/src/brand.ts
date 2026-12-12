import brand from "../../../brand.json";

/**
 * The product's name, from `brand.json`, the one place it is defined (`pnpm rename-brand`
 * changes it there and everywhere else).
 */
export const PRODUCT_NAME: string = brand.name;

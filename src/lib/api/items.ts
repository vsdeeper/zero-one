import type { NewItemDto } from './bindings/NewItemDto';
import type { ItemDto } from './bindings/ItemDto';
import { call, Command } from './ipc';

/** 对外统一命名，类型由 ts-rs 生成，避免手写与后端漂移 */
export type Item = ItemDto;
export type NewItem = NewItemDto;

export function listItems(): Promise<Item[]> {
  return call<Item[]>(Command.ListItems);
}

export function createItem(input: NewItem): Promise<Item> {
  return call<Item>(Command.CreateItem, { input });
}

export function deleteItem(id: string): Promise<number> {
  return call<number>(Command.DeleteItem, { id });
}

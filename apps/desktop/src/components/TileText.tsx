/** Shared contents of a catalog tile, without artwork, controls or trust state. */
export function TileText({ title, detail }: { title: string; detail: string }) {
    return <>
        <h3 className="tile-title">{title}</h3>
        <p className="tile-sub">{detail}</p>
    </>;
}

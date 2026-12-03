/**
 * "Details" (FR-25.10): the own raw game data, like the official client's viewer. Collapsed by
 * default. Only the user's own values; nobody else's context or identity reaches Mumcord.
 */
import { useTranslation } from "react-i18next";
import { Disclosure } from "../../components/Disclosure";
import { vectorText, type ViewerOwnData } from "./viewerModel";

export function ViewerDetails({ own }: { own: ViewerOwnData }) {
  const { t, i18n } = useTranslation("settings");
  const locale = i18n.language;
  const rows: [string, string][] = [
    [t("positional.viewer.details.avatarPosition"), vectorText(own.avatar.position, locale)],
    [t("positional.viewer.details.avatarDirection"), vectorText(own.avatar.front, locale)],
    [t("positional.viewer.details.cameraPosition"), vectorText(own.camera.position, locale)],
    [t("positional.viewer.details.cameraDirection"), vectorText(own.camera.front, locale)],
    [t("positional.viewer.details.context"), own.context],
    [t("positional.viewer.details.identity"), own.identity],
  ];
  return (
    <Disclosure title={t("positional.viewer.details.title")}>
      <table className="pos-details">
        <tbody>
          {rows.map(([label, value]) => (
            <tr key={label}>
              <th scope="row">{label}</th>
              <td>{value}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </Disclosure>
  );
}

import { PersonaDetails } from "@web/routes/persona/details";
import { useParams } from "react-router-dom";

/** `/assistants/:personaId` shows an assistant or agent (`/assistants/new` is the New Assistant dialog). */
export default function PersonaPage() {
  const { personaId = "" } = useParams();
  return <PersonaDetails key={personaId} id={personaId} />;
}

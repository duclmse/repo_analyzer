import java.util.List;
import java.util.ArrayList;

public class ExternalImport {
    private List<String> items;

    public void add(String item) {
        items = new ArrayList<>();
        items.add(item);
    }

    public List<String> getItems() {
        return items;
    }
}
